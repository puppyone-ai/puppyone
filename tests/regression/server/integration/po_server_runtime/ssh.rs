use po_client::server_access::ssh::Access;
#[cfg(unix)]
use po_client::server_access::terminal::Output;
use super::super::files::Grant;
use super::super::protocol::Request;
use super::*;
use core::prelude::v1::test;

const FOLDER: &str = "6f2c9f43-3c1b-4a8e-9c4e-1a2b3c4d5e6f";
const DEVICE: &str = "0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f";
const ACCOUNT: &str = "1e8a6c52-2222-4b3a-9c3f-6b5a4c3d2e1f";

struct Shared(std::path::PathBuf, Mutex<bool>);
impl Folders for Shared {
    fn resolve(&self, folder: &str) -> Option<Grant> {
        (folder == FOLDER).then(|| Grant {
            root: self.0.clone(),
            active: *self.1.lock().unwrap(),
            capabilities: vec![
                Capability::Read,
                Capability::Write,
                Capability::Shell,
                Capability::Agent,
            ],
        })
    }
}
struct Ca(PublicKey);
impl Authorities for Ca {
    fn keys(&self, _: bool) -> Vec<PublicKey> {
        vec![self.0.clone()]
    }
}
fn now() -> u64 {
    Connection::now()
}
fn certificate(
    ca: &PrivateKey,
    user: &PrivateKey,
    principal: &str,
    key_id: &str,
    window: (u64, u64),
) -> String {
    let mut builder = ssh_key::certificate::Builder::new(
        [7u8; 16],
        user.public_key().key_data().clone(),
        window.0,
        window.1,
    )
    .unwrap();
    builder.cert_type(CertType::User).unwrap();
    builder.key_id(key_id).unwrap();
    builder.valid_principal(principal).unwrap();
    builder.extension("permit-pty", "").unwrap();
    builder.sign(ca).unwrap().to_openssh().unwrap()
}

/// A folder over SSH end to end, in memory: the certificate from the
/// authority signs in, the files channel works, and nothing else does.
#[tokio::test]
async fn a_folder_is_reached_only_with_the_clouds_certificate_for_this_device() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    std::fs::write(root.join("note.md"), "hello").unwrap();
    let ca = new_key();
    let host_key = new_key();
    let shared = Arc::new(Shared(root.clone(), Mutex::new(true)));
    let host = ServerSsh::new(
        Arc::new(ServerIdentity {
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            key: host_key.clone(),
        }),
        Arc::new(Ca(ca.public_key().clone())),
        shared.clone(),
        None,
    );
    let window = (now() - 60, now() + 300);
    let connect = |user: PrivateKey, certificate: String, host_line: String| {
        let host = host.clone();
        async move {
            let (a, b) = tokio::io::duplex(256 * 1024);
            tokio::spawn(async move { host.serve(a, FOLDER.into()).await });
            Access::connect(b, FOLDER, user, &certificate, &host_line).await
        }
    };
    let user = new_key();
    let access = connect(
        user.clone(),
        certificate(&ca, &user, DEVICE, &format!("user:{ACCOUNT}"), window),
        public_line(&host_key),
    )
    .await
    .expect("signed in");
    let files = access.files().await.unwrap();
    let read = files
        .request(&Request::Read {
            path: "note.md".into(),
        })
        .await
        .unwrap();
    assert_eq!(read["content_base64"], "aGVsbG8=");
    // No execution service here: a shell is refused, the session lives on.
    assert!(access.terminal("shell", 80, 24).await.is_err());
    assert!(
        files
            .request(&Request::List {
                path: String::new()
            })
            .await
            .is_ok()
    );
    // Unsharing the folder ends what it allowed.
    *shared.1.lock().unwrap() = false;
    assert_eq!(
        files
            .request(&Request::Read {
                path: "note.md".into()
            })
            .await
            .unwrap_err()
            .code,
        "folder_unavailable"
    );
    *shared.1.lock().unwrap() = true;
    // Refused: another device, another account, expired, another
    // authority, and a host the Cloud did not register.
    for (principal, key_id, window, signer, host_line) in [
        (
            DEVICE,
            format!("exec-v1:{ACCOUNT}:{DEVICE}"),
            window,
            ca.clone(),
            public_line(&host_key),
        ),
        (
            DEVICE,
            format!("exec-v1:{ACCOUNT}:{FOLDER}"), // No personal Host opt-in
            window,
            ca.clone(),
            public_line(&host_key),
        ),
        (
            "other-device",
            format!("user:{ACCOUNT}"),
            window,
            ca.clone(),
            public_line(&host_key),
        ),
        (
            DEVICE,
            "user:someone-else".to_owned(),
            window,
            ca.clone(),
            public_line(&host_key),
        ),
        (
            DEVICE,
            format!("user:{ACCOUNT}"),
            (now() - 600, now() - 300),
            ca.clone(),
            public_line(&host_key),
        ),
        (
            DEVICE,
            format!("user:{ACCOUNT}"),
            window,
            new_key(),
            public_line(&host_key),
        ),
        (
            DEVICE,
            format!("user:{ACCOUNT}"),
            window,
            ca.clone(),
            public_line(&new_key()),
        ),
    ] {
        let user = new_key();
        let refused = connect(
            user.clone(),
            certificate(&signer, &user, principal, &key_id, window),
            host_line,
        )
        .await;
        assert!(refused.is_err(), "{principal} {key_id}");
    }
    // Refused too: a certificate with critical options, and a login for
    // a folder other than the one the tunnel was admitted for.
    let user = new_key();
    let mut builder = ssh_key::certificate::Builder::new(
        [8u8; 16],
        user.public_key().key_data().clone(),
        window.0,
        window.1,
    )
    .unwrap();
    builder.cert_type(CertType::User).unwrap();
    builder.key_id(format!("user:{ACCOUNT}")).unwrap();
    builder.valid_principal(DEVICE).unwrap();
    builder.critical_option("force-command", "true").unwrap();
    let forced = builder.sign(&ca).unwrap().to_openssh().unwrap();
    assert!(connect(user, forced, public_line(&host_key)).await.is_err());
    let user = new_key();
    let (a, b) = tokio::io::duplex(256 * 1024);
    let serving = host.clone();
    tokio::spawn(async move { serving.serve(a, FOLDER.into()).await });
    let elsewhere = Access::connect(
        b,
        "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
        user.clone(),
        &certificate(&ca, &user, DEVICE, &format!("user:{ACCOUNT}"), window),
        &public_line(&host_key),
    )
    .await;
    assert!(elsewhere.is_err());
}

/// Runs without a sandbox, for the bridge alone.
#[cfg(unix)]
struct Plain;
#[cfg(unix)]
impl super::super::process_channel::Execution for Plain {
    fn prepare(
        &self,
        _: &std::path::Path,
        run: &super::super::process_channel::Run,
    ) -> Result<super::super::process_channel::Prepared, &'static str> {
        let args = match run {
            super::super::process_channel::Run::Command(command)
            | super::super::process_channel::Run::Scoped(command) => {
                vec!["-c".into(), command.clone()]
            }
            super::super::process_channel::Run::Shell => Vec::new(),
            super::super::process_channel::Run::Agent(_)
            | super::super::process_channel::Run::SignIn(_) => {
                return Err("launcher_unavailable");
            }
        };
        Ok(super::super::process_channel::Prepared {
            program: "/bin/sh".into(),
            args,
            env: vec![("PATH".into(), "/usr/bin:/bin".into())],
        })
    }
}
#[cfg(unix)]
async fn collect(mut channel: Channel<russh::client::Msg>) -> (String, String, Option<u32>) {
    let (mut out, mut err, mut status) = (Vec::new(), Vec::new(), None);
    while let Some(message) = channel.wait().await {
        match message {
            russh::ChannelMsg::Data { data } => out.extend_from_slice(&data),
            russh::ChannelMsg::ExtendedData { data, ext: 1 } => err.extend_from_slice(&data),
            russh::ChannelMsg::ExitStatus { exit_status } => status = Some(exit_status),
            russh::ChannelMsg::Close => break,
            _ => {}
        }
    }
    (
        String::from_utf8_lossy(&out).into_owned(),
        String::from_utf8_lossy(&err).into_owned(),
        status,
    )
}

/// The host against the real OpenSSH client, as an external Agent uses
/// it, with this computer's folder sandbox: OpenSSH without a terminal
/// sends EOF right after its exec request; output is binary safe with
/// its exit status; piped input arrives; writes stay in the folder and
/// the App's data is hidden; only this folder's certificate signs in;
/// no port forwarding and no SFTP.
#[tokio::test(flavor = "multi_thread")]
async fn the_openssh_client_reaches_only_the_sandboxed_folder() {
    use std::process::Command;
    // macOS ships both; elsewhere a runner without them skips.
    let tools = ["ssh", "ssh-keygen"].iter().all(|tool| {
        Command::new("/usr/bin/which")
            .arg(tool)
            .output()
            .is_ok_and(|o| o.status.success())
    });
    let mechanism = super::super::process_channel::Mechanism::detect();
    assert!(
        !cfg!(target_os = "macos") || (tools && mechanism.is_some()),
        "macOS must provide OpenSSH and the folder sandbox"
    );
    let (true, Some(mechanism)) = (tools, mechanism) else {
        return;
    };
    // Linux mounts a private, writable /tmp. Keep these sibling probes on
    // the real read-only tree so a scratch file cannot satisfy the write.
    #[cfg(target_os = "linux")]
    let temp = tempfile::tempdir_in("/var/tmp").unwrap();
    #[cfg(not(target_os = "linux"))]
    let temp = tempfile::tempdir().unwrap();
    let work = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let root = work.join("Shared");
    let app_data = work.join("AppData");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&app_data).unwrap();
    std::fs::write(root.join("note.md"), "# note\n").unwrap();
    std::fs::write(app_data.join("device-key"), "SECRET-DEVICE-KEY").unwrap();
    let keygen = |args: &[&str]| {
        assert!(
            Command::new("ssh-keygen")
                .arg("-q")
                .args(args)
                .current_dir(&work)
                .status()
                .unwrap()
                .success()
        )
    };
    keygen(&["-t", "ed25519", "-N", "", "-f", "ca"]);
    keygen(&["-t", "ed25519", "-N", "", "-f", "user"]);
    let identity = format!("user:{ACCOUNT}");
    keygen(&[
        "-s", "ca", "-I", &identity, "-n", DEVICE, "-V", "-1m:+5m", "user.pub",
    ]);
    let ca =
        PublicKey::from_openssh(&std::fs::read_to_string(work.join("ca.pub")).unwrap()).unwrap();
    let host_key = new_key();
    let sandbox = super::super::process_channel::FolderSandbox {
        mechanism: Some(mechanism),
        home: work.clone(),
        app_data: vec![app_data.clone()],
        search_path: "/usr/bin:/bin".into(),
        temp: vec![],
    };
    let host = ServerSsh::new(
        Arc::new(ServerIdentity {
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            key: host_key.clone(),
        }),
        Arc::new(Ca(ca)),
        Arc::new(Shared(root.clone(), Mutex::new(true))),
        Some(Arc::new(sandbox)),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let host = host.clone();
            tokio::spawn(async move { host.serve(socket, FOLDER.into()).await });
        }
    });
    std::fs::write(
        work.join("known_hosts"),
        format!("[127.0.0.1]:{port} {}\n", public_line(&host_key)),
    )
    .unwrap();
    let ssh = |args: &[&str], input: Option<&'static [u8]>, user: &str| {
        let mut command = tokio::process::Command::new("ssh");
        command
            .args([
                "-F",
                "/dev/null",
                "-p",
                &port.to_string(),
                "-o",
                "BatchMode=yes",
            ])
            .args([
                "-o",
                "IdentitiesOnly=yes",
                "-o",
                "StrictHostKeyChecking=yes",
            ])
            .arg("-o")
            .arg(format!("IdentityFile={}", work.join("user").display()))
            .arg("-o")
            .arg(format!(
                "CertificateFile={}",
                work.join("user-cert.pub").display()
            ))
            .arg("-o")
            .arg(format!(
                "UserKnownHostsFile={}",
                work.join("known_hosts").display()
            ))
            .args(["-o", "ConnectTimeout=10"])
            .args(&args[..args.len() - 1])
            .arg(format!("{user}@127.0.0.1"))
            .arg(args[args.len() - 1])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        async move {
            use tokio::io::AsyncWriteExt as _;
            let mut child = command.spawn().unwrap();
            let mut stdin = child.stdin.take().unwrap();
            if let Some(input) = input {
                stdin.write_all(input).await.unwrap();
            }
            drop(stdin);
            let output = tokio::time::timeout(Duration::from_secs(60), child.wait_with_output())
                .await
                .expect("ssh finished")
                .unwrap();
            (
                output.status.code(),
                output.stdout,
                String::from_utf8_lossy(&output.stderr).into_owned(),
            )
        }
    };

    let (status, out, err) = ssh(&["printf '\\000\\377\\n'; exit 7"], None, FOLDER).await;
    assert_eq!(
        (status, out.as_slice()),
        (Some(7), &b"\0\xff\n"[..]),
        "{err}"
    );
    // The host keeps serving after a command whose input closed at once.
    let (_, out, err) = ssh(&["cat note.md"], None, FOLDER).await;
    assert_eq!(String::from_utf8_lossy(&out), "# note\n", "{err}");

    let (_, out, err) = ssh(
        &["cat > piped.txt; pwd; wc -c < piped.txt"],
        Some(b"piped-input\n"),
        FOLDER,
    )
    .await;
    let lines: Vec<String> = String::from_utf8_lossy(&out)
        .lines()
        .map(|line| line.trim().to_owned())
        .collect();
    assert_eq!(
        lines,
        [root.to_string_lossy().into_owned(), "12".into()],
        "{err}"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("piped.txt")).unwrap(),
        "piped-input\n"
    );

    let outside = work.join(format!(".puppyone-sandbox-probe-{}", std::process::id()));
    let probe = format!(
        "touch '{}'; echo touch=$?; cat '{}'; echo cat=$?",
        outside.display(),
        app_data.join("device-key").display()
    );
    let (_, out, _) = ssh(&[probe.as_str()], None, FOLDER).await;
    let out = String::from_utf8_lossy(&out);
    assert!(!out.contains("touch=0") && out.contains("touch="), "{out}");
    assert!(!out.contains("cat=0") && out.contains("cat="), "{out}");
    assert!(!out.contains("SECRET-DEVICE-KEY"));
    assert!(!outside.exists());

    let (status, _, err) = ssh(&["true"], None, "dddddddd-dddd-4ddd-8ddd-dddddddddddd").await;
    assert_eq!(status, Some(255));
    assert!(err.contains("Permission denied"), "{err}");

    let (status, _, _) = ssh(
        &[
            "-o",
            "ExitOnForwardFailure=yes",
            "-W",
            "127.0.0.1:22",
            "unused",
        ],
        None,
        FOLDER,
    )
    .await;
    assert_eq!(status, Some(255), "no port forwarding");
    let (status, _, _) = ssh(&["-s", "sftp"], None, FOLDER).await;
    assert_ne!(status, Some(0), "no SFTP");
}

/// A command and a terminal run in the folder over the session: output,
/// errors and the exit status come back; an unknown launcher is told why.
#[cfg(unix)]
#[tokio::test]
async fn commands_and_terminals_run_in_the_folder() {
    crate::testing::install_fixture_providers();
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let (ca, host_key, user) = (new_key(), new_key(), new_key());
    let host = ServerSsh::new(
        Arc::new(ServerIdentity {
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            key: host_key.clone(),
        }),
        Arc::new(Ca(ca.public_key().clone())),
        Arc::new(Shared(root.clone(), Mutex::new(true))),
        Some(Arc::new(Plain)),
    );
    let (a, b) = tokio::io::duplex(256 * 1024);
    let watching = host.clone();
    tokio::spawn(async move { host.serve(a, FOLDER.into()).await });
    let window = (now() - 60, now() + 300);
    let access = Access::connect(
        b,
        FOLDER,
        user.clone(),
        &certificate(&ca, &user, DEVICE, &format!("user:{ACCOUNT}"), window),
        &public_line(&host_key),
    )
    .await
    .unwrap();
    let ran = access.exec("pwd; printf oops >&2; exit 3").await.unwrap();
    let (out, err, status) = collect(ran).await;
    assert_eq!(out.trim(), root.to_string_lossy());
    assert_eq!((err.as_str(), status), ("oops", Some(3)));
    let terminal = access.terminal("shell", 80, 24).await.unwrap();
    assert_eq!(watching.running()[0].kind, "shell");
    terminal
        .data(&b"echo $((40 + 2)); exit 0\n"[..])
        .await
        .unwrap();
    let (out, _, status) = collect(terminal).await;
    assert!(out.contains("42"), "{out}");
    assert_eq!(status, Some(0));
    let agent = access.terminal("codex", 80, 24).await.unwrap();
    let (_, err, status) = collect(agent).await;
    assert!(err.contains("launcher_unavailable"), "{err}");
    assert_eq!(status, Some(126));
    // As a view drives it: input as bytes, a resize, and how it ended.
    let mut session = access.session("shell", 80, 24).await.unwrap();
    session.resize(100, 40).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    session
            .input("for _ in 1 2 3 4 5; do s=$(stty size); echo \"$s\"; [ \"$s\" = \"40 100\" ] && break; sleep 0.1; done; exit 5\n".as_bytes())
            .await;
    let mut out = Vec::new();
    let status = loop {
        match session.next().await {
            Output::Data(data) => out.extend(data),
            Output::Exit(status) => break Some(status),
            Output::Closed => break None,
        }
    };
    assert_eq!(status, Some(5));
    assert!(
        String::from_utf8_lossy(&out).contains("40 100"),
        "{}",
        String::from_utf8_lossy(&out)
    );
    // Anything but a launcher is refused.
    let refused = access.session("bash -c x", 80, 24).await.err().unwrap();
    assert_eq!(refused.code, "not_allowed");
}

/// What the host was asked to run, without running it.
#[cfg(unix)]
#[derive(Default)]
struct Recording(Mutex<Vec<super::super::process_channel::Run>>);
#[cfg(unix)]
impl super::super::process_channel::Execution for Recording {
    fn prepare(
        &self,
        _: &std::path::Path,
        run: &super::super::process_channel::Run,
    ) -> Result<super::super::process_channel::Prepared, &'static str> {
        self.0.lock().unwrap().push(run.clone());
        Ok(super::super::process_channel::Prepared {
            program: "/bin/sh".into(),
            // Keep the fixture alive until the Client has inspected the session.
            args: vec!["-c".into(), "echo signing in; read -r reply".into()],
            env: vec![("PATH".into(), "/usr/bin:/bin".into())],
        })
    }
}

/// A person at another computer signs one of this computer's Agents in
/// over a terminal (`<launcher> --sign-in`): the host runs that Agent's
/// own sign-in, as an Agent of the folder; an Agent without one, or a
/// folder that does not allow Agents, is refused.
#[cfg(unix)]
#[tokio::test]
async fn another_computer_signs_an_agent_in_over_a_terminal() {
    crate::testing::install_fixture_providers();
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let (ca, host_key, user) = (new_key(), new_key(), new_key());
    let recording = Arc::new(Recording::default());
    let host = ServerSsh::new(
        Arc::new(ServerIdentity {
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            key: host_key.clone(),
        }),
        Arc::new(Ca(ca.public_key().clone())),
        Arc::new(Shared(root.clone(), Mutex::new(true))),
        Some(recording.clone()),
    );
    let (a, b) = tokio::io::duplex(256 * 1024);
    let watching = host.clone();
    tokio::spawn(async move { host.serve(a, FOLDER.into()).await });
    let window = (now() - 60, now() + 300);
    let access = Access::connect(
        b,
        FOLDER,
        user.clone(),
        &certificate(&ca, &user, DEVICE, &format!("user:{ACCOUNT}"), window),
        &public_line(&host_key),
    )
    .await
    .unwrap();
    let signing_in = access
        .terminal(&super::super::protocol::sign_in_launcher("codex"), 80, 24)
        .await
        .unwrap();
    assert_eq!(
        recording.0.lock().unwrap().as_slice(),
        [super::super::process_channel::Run::SignIn("codex".into())]
    );
    let running = watching.running();
    assert_eq!(running.len(), 1);
    assert_eq!(running[0].kind, "agent");
    assert_eq!(running[0].launcher, "codex");
    signing_in.data(&b"continue\n"[..]).await.unwrap();
    let (out, _, status) = tokio::time::timeout(Duration::from_secs(10), collect(signing_in))
        .await
        .expect("fixture received terminal input and exited");
    assert!(out.contains("signing in"), "{out}");
    assert_eq!(status, Some(0));
    for refused in ["pi --sign-in", "shell --sign-in", "codex --sign-in --yes"] {
        let error = access.terminal(refused, 80, 24).await.err().unwrap();
        assert_eq!(error.code, "not_allowed", "{refused}");
    }
    assert_eq!(recording.0.lock().unwrap().len(), 1);
}

#[test]
fn only_safe_environment_crosses() {
    for name in ["TERM", "LANG", "LC_ALL", "COLORTERM"] {
        assert!(safe_env(name), "{name}");
    }
    for name in ["PATH", "LD_PRELOAD", "LC_", "lc_all"] {
        assert!(!safe_env(name), "{name}");
    }
}

#[tokio::test]
async fn computer_credential_cannot_reconnect_or_outlive_the_folder_grant() {
    let root = tempfile::tempdir().unwrap();
    let (ca, key, client) = (new_key(), new_key(), new_key());
    let shared = Arc::new(Shared(root.path().to_owned(), Mutex::new(true)));
    let mut host = ServerSsh::new(
        Arc::new(ServerIdentity {
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            key: key.clone(),
        }),
        Arc::new(Ca(ca.public_key().clone())),
        shared.clone(),
        Some(Arc::new(super::super::testing::Plain)),
    );
    host.enable_computer_cli(None);
    let open = |scope: String| {
        let (a, b) = tokio::io::duplex(256 * 1024);
        let host = host.clone();
        let key = public_line(&key);
        let cert = certificate(&ca, &client, DEVICE, &scope, (now() - 30, now() + 300));
        let client = client.clone();
        tokio::spawn(async move { host.serve(a, FOLDER.into()).await });
        async move { Access::connect(b, FOLDER, client, &cert, &key).await }
    };
    assert!(open(format!("exec-v1:{ACCOUNT}:{DEVICE}")).await.is_err());
    let id = format!("exec-v1:{ACCOUNT}:{FOLDER}");
    let access = open(id.clone()).await.unwrap();
    assert!(open(id).await.is_err());
    *shared.1.lock().unwrap() = false;
    assert!(access.exec("echo refused").await.is_err());
}

/// The same test binary runs a Server child with a fresh key and an isolated
/// folder. Only the ephemeral test CA's public key crosses into that process.
#[cfg(all(target_os = "macos", feature = "native-probes"))]
#[tokio::test]
async fn computer_exec_reaches_a_separate_sandboxed_server_over_loopback() {
    use super::super::process_channel::FolderSandbox;
    use std::net::Ipv4Addr;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    const PORT: &str = "PO_TEST_COMPUTER_PORT";
    const CA: &str = "PO_TEST_COMPUTER_CA";
    let test = std::thread::current().name().unwrap().to_owned();
    let exercise = async {
        if let Ok(port) = std::env::var(PORT) {
            let mut stream =
                TcpStream::connect((Ipv4Addr::LOCALHOST, port.parse::<u16>().unwrap()))
                    .await
                    .unwrap();
            let root = std::env::current_dir().unwrap();
            let home = root.parent().unwrap().to_owned();
            let key = new_key();
            let public = public_line(&key);
            let mut host = ServerSsh::new(
                Arc::new(ServerIdentity {
                    account: ACCOUNT.into(),
                    device: DEVICE.into(),
                    key,
                }),
                Arc::new(Ca(
                    PublicKey::from_openssh(&std::env::var(CA).unwrap()).unwrap()
                )),
                Arc::new(Shared(root, Mutex::new(true))),
                Some(Arc::new(FolderSandbox::detect(home, vec![], String::new()))),
            );
            host.enable_computer_cli(None);
            stream.write_u16(public.len() as u16).await.unwrap();
            stream.write_all(public.as_bytes()).await.unwrap();
            assert!(host.serve(stream, FOLDER.into()).await);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("shared");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(dir.path().join("private"), "outside").unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let (ca, client) = (new_key(), new_key());
        let mut child = tokio::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &test, "--nocapture"])
            .current_dir(&root)
            .env_clear()
            .env(PORT, listener.local_addr().unwrap().port().to_string())
            .env(CA, public_line(&ca))
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut public = vec![0; stream.read_u16().await.unwrap() as usize];
        stream.read_exact(&mut public).await.unwrap();
        let cert = certificate(
            &ca,
            &client,
            DEVICE,
            &format!("exec-v1:{ACCOUNT}:{FOLDER}"),
            (now() - 30, now() + 300),
        );
        let access = Access::connect(
            stream,
            FOLDER,
            client,
            &cert,
            std::str::from_utf8(&public).unwrap(),
        )
        .await
        .unwrap();
        let channel = access
            .exec("echo done > result && cat result && ! cat ../private 2>/dev/null")
            .await
            .unwrap();
        channel.eof().await.unwrap();
        let (out, err, code) = collect(channel).await;
        assert_eq!(code, Some(0), "{err}");
        assert_eq!(out, "done\n");
        assert_eq!(
            std::fs::read_to_string(root.join("result")).unwrap(),
            "done\n"
        );
        assert!(access.exec("echo second").await.is_err());
        access.close().await;
        assert!(child.wait().await.unwrap().success());
    };
    tokio::time::timeout(Duration::from_secs(20), exercise)
        .await
        .unwrap();
}

#[tokio::test]
async fn apps_credentials_cannot_open_files_execute_or_pty_even_on_a_shared_folder() {
    struct App;
    impl po_server_ports::apps::Apps for App {
        fn handle(&self, _: &str, _: po_contracts::apps::Request) -> po_contracts::apps::Reply {
            unreachable!()
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let ca = new_key();
    let host_key = new_key();
    let mut host = ServerSsh::new(
        Arc::new(ServerIdentity {
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            key: host_key.clone(),
        }),
        Arc::new(Ca(ca.public_key().clone())),
        Arc::new(Shared(tmp.path().into(), Mutex::new(true))),
        None,
    );
    host.enable_computer_cli(None);
    host.apps = Some(Arc::new(App));
    let connect = |host: ServerSsh, user: PrivateKey, cert: String| {
        let host_line = public_line(&host_key);
        async move {
            let (a, b) = tokio::io::duplex(256 * 1024);
            tokio::spawn(async move { host.serve(a, FOLDER.into()).await });
            Access::connect(b, FOLDER, user, &cert, &host_line).await
        }
    };
    let user = new_key();
    let cert = |id: &str| certificate(&ca, &user, DEVICE, id, (now() - 60, now() + 300));
    let app = cert(&format!("apps-v1:{ACCOUNT}:{FOLDER}"));
    assert!(
        connect(host.clone(), user.clone(), app.clone())
            .await
            .is_err()
    );
    let endpoint = host.apps_endpoint().unwrap();
    for id in [
        format!("user:{ACCOUNT}"),
        format!("apps-v1:{ACCOUNT}:{DEVICE}"),
        format!("exec-v1:{ACCOUNT}:{FOLDER}"),
    ] {
        assert!(
            connect(endpoint.clone(), user.clone(), cert(&id))
                .await
                .is_err()
        );
    }
    let access = connect(endpoint.clone(), user.clone(), app.clone())
        .await
        .unwrap();
    assert!(access.files().await.is_err());
    assert!(access.exec("true").await.is_err());
    assert!(access.terminal("shell", 80, 24).await.is_err());
    assert!(connect(endpoint, user, app).await.is_err());
}
