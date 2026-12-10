//! The window's Agent client over the local Host socket: the Host process
//! runs the engine, the window speaks the Host protocol to it.
use super::super::agent_host_client::AgentHostClient;
use super::super::host_connection::{HostConnection, HostConnectError};
use super::super::project_agent_client::create_project_agent_client_provider;
use super::super::test_host::{ServingHost, run_local as run, serve_answering_host};
use crate::agent::contract::host_protocol::{
    ClientHello, ClientMessage, HOST_PROTOCOL_VERSION, HostMessage, RefusalCode, decode_line,
    encode_line, local_host_paths,
};
use crate::agent::contract::protocol::{
    AgentRequest, AgentResponse, ListSessions, RuntimeQuery, SessionTarget,
};
use crate::features::session_ports::local::engine::agent_client_port::AgentClientPort;
use crate::features::session_ports::local::engine::agent_controller_state::{
    AgentSessionPreparation, ReplicaStatus,
};
use crate::features::session_ports::local::engine::agent_session_controller::AgentSessionController;
use crate::features::session_ports::local::engine::ui_runtime::TokioUiRuntime;
use core::prelude::v1::test;
use std::io::{BufRead, BufReader, Write};
use std::rc::Rc;

struct Fixture {
    _data: tempfile::TempDir,
    _workspace: tempfile::TempDir,
    data_dir: std::path::PathBuf,
    root: String,
    serving: ServingHost,
}

fn serve() -> Fixture {
    // Short paths: a Unix socket path must stay under ~104 bytes.
    let data = tempfile::Builder::new().prefix("po-h").tempdir_in("/tmp").expect("data");
    let workspace = tempfile::tempdir().expect("workspace");
    let root = std::fs::canonicalize(workspace.path())
        .expect("root")
        .to_string_lossy()
        .into_owned();
    let serving = serve_answering_host(data.path());
    Fixture {
        data_dir: data.path().to_path_buf(),
        _data: data,
        _workspace: workspace,
        root,
        serving,
    }
}

async fn eventually(condition: impl Fn() -> bool) {
    for _ in 0..800 {
        if condition() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(condition(), "the condition never held");
}

#[test]
fn the_socket_and_its_token_are_private_to_this_user() {
    let fixture = serve();
    let paths = local_host_paths(&fixture.data_dir);
    use std::os::unix::fs::PermissionsExt;
    for path in [&paths.socket, &paths.token] {
        let mode = std::fs::metadata(path).expect("exists").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{}", path.display());
    }
    fixture.serving.stop();
    assert!(!paths.socket.exists());
}

#[test]
fn a_typed_request_crosses_the_socket_and_comes_back_typed() {
    let fixture = serve();
    let connection = HostConnection::connect(&fixture.data_dir, "socket-test").expect("connect");
    assert_eq!(connection.welcome().protocol_version, HOST_PROTOCOL_VERSION);
    assert_eq!(connection.welcome().host_version, "0.6.0-test");
    connection.authorize_roots(vec![fixture.root.clone()]);
    let root = fixture.root.clone();
    run(async move {
        let inspection = connection
            .request(AgentRequest::DiscoverRuntimes(RuntimeQuery {
                root_path: Some(root.clone()),
                ..Default::default()
            }))
            .await
            .expect("discover");
        assert!(matches!(inspection, AgentResponse::Inspection(_)));
        let listed = connection
            .request(AgentRequest::ListSessions(ListSessions {
                root_path: root,
                ..Default::default()
            }))
            .await
            .expect("list");
        assert!(matches!(listed, AgentResponse::Sessions(_)));
        // A root this connection never opened is refused by the Host.
        let refused = connection
            .request(AgentRequest::ListSessions(ListSessions {
                root_path: "/nowhere-authorized".into(),
                ..Default::default()
            }))
            .await;
        assert!(refused.is_err());
    });
    fixture.serving.stop();
}

#[test]
fn a_controller_prepares_a_session_and_renders_its_turn_through_the_host_socket() {
    let fixture = serve();
    let connection = HostConnection::connect(&fixture.data_dir, "socket-test").expect("connect");
    let root = fixture.root.clone();
    let runtime = TokioUiRuntime::create();
    run(async move {
        let client = AgentHostClient::connect(connection.clone(), 0, &runtime);
        connection.authorize_roots(vec![root.clone()]);
        let port: Rc<dyn AgentClientPort> = client.clone();
        let provider = create_project_agent_client_provider(Rc::new(move || Some(port.clone())));
        let controller = AgentSessionController::new(&root, provider, runtime.clone());
        assert!(controller.initialize_for_runtime("codex").await.expect("initialize"));
        assert!(controller.prepare_session().await);
        assert_eq!(
            controller.get_snapshot().session_preparation,
            AgentSessionPreparation::Ready
        );
        eventually(|| controller.get_snapshot().replica_status == ReplicaStatus::Live).await;
        assert!(controller.submit("Hello over the socket").await.expect("submit"));
        eventually(|| {
            controller.store().read(|state| {
                state
                    .projection
                    .messages
                    .iter()
                    .any(|message| message.text == "Hello over the socket")
            })
        })
        .await;
        assert_eq!(controller.get_snapshot().error, None);
        controller.dispose(false);
        drop(client);
    });
    fixture.serving.stop();
}

#[test]
fn a_turn_keeps_running_after_the_window_leaves_and_a_new_connection_finds_it() {
    let fixture = serve();
    let root = fixture.root.clone();
    let runtime = TokioUiRuntime::create();
    let data_dir = fixture.data_dir.clone();
    run(async move {
        let first = HostConnection::connect(&data_dir, "first-window").expect("connect");
        first.authorize_roots(vec![root.clone()]);
        let session_id = {
            let client = AgentHostClient::connect(first.clone(), 0, &runtime);
            let port: Rc<dyn AgentClientPort> = client.clone();
            let provider =
                create_project_agent_client_provider(Rc::new(move || Some(port.clone())));
            let controller = AgentSessionController::new(&root, provider, runtime.clone());
            assert!(controller.initialize_for_runtime("codex").await.expect("initialize"));
            assert!(controller.prepare_session().await);
            eventually(|| controller.get_snapshot().replica_status == ReplicaStatus::Live).await;
            assert!(controller.submit("an endless task").await.expect("submit"));
            let id = controller.get_snapshot().session.expect("session").id;
            // The window vanishes without closing anything.
            drop(controller);
            drop(client);
            id
        };
        first.close();

        // Another window (or the same one, reconnected) attaches and finds
        // the turn still running in the Host.
        let second = HostConnection::connect(&data_dir, "second-window").expect("reconnect");
        second.authorize_roots(vec![root.clone()]);
        let attached = second
            .request(AgentRequest::AttachSession(SessionTarget {
                root_path: root.clone(),
                session_id: session_id.clone(),
                instance_id: None,
            }))
            .await
            .expect("attach");
        let AgentResponse::FeedReceipt(receipt) = attached else {
            panic!("not a feed receipt");
        };
        let snapshot = receipt.snapshot.expect("a valid snapshot");
        assert_eq!(snapshot.session.id, session_id);
        assert!(
            snapshot.control.execution.active_turn_id.is_some(),
            "the turn outlived its window: {:?}",
            snapshot.control.execution
        );
    });
    fixture.serving.stop();
}

#[test]
fn the_host_refuses_a_stranger_and_an_unshared_version() {
    let fixture = serve();
    let paths = local_host_paths(&fixture.data_dir);
    let greet = |hello: ClientHello| {
        let mut stream = std::os::unix::net::UnixStream::connect(&paths.socket).expect("socket");
        let line = encode_line(&ClientMessage::Hello(hello)).unwrap();
        stream.write_all(&line).unwrap();
        let mut reply = Vec::new();
        BufReader::new(stream).read_until(b'\n', &mut reply).unwrap();
        decode_line::<HostMessage>(&reply).unwrap()
    };
    let token = std::fs::read_to_string(&paths.token).unwrap();
    let HostMessage::Refused(stranger) = greet(ClientHello {
        protocol_version: HOST_PROTOCOL_VERSION,
        min_protocol_version: HOST_PROTOCOL_VERSION,
        client: "stranger".into(),
        token: "not-the-token".into(),
    }) else {
        panic!("a stranger was welcomed");
    };
    assert_eq!(stranger.code, RefusalCode::Unauthorized);
    let HostMessage::Refused(future) = greet(ClientHello {
        protocol_version: HOST_PROTOCOL_VERSION + 5,
        min_protocol_version: HOST_PROTOCOL_VERSION + 4,
        client: "from-the-future".into(),
        token: token.trim().into(),
    }) else {
        panic!("an unshared version was welcomed");
    };
    assert_eq!(future.code, RefusalCode::VersionUnsupported);
    assert!(matches!(
        HostConnection::connect(std::path::Path::new("/tmp/po-no-host-here"), "x"),
        Err(HostConnectError::NotRunning(_))
    ));
    fixture.serving.stop();
}
