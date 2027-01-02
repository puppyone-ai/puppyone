//! End-to-end real `russh` Ed25519-certificate loopback tests for Channel 1
//! (`puppyone-agent-session`) multiplexed alongside Channel 2 (`puppyone-files`).
use super::test_harness::*;
use super::*;
use crate::agent::contract::session_port::{
    DurableRunState, InputPart, ProviderCapability, SessionControlAction, SessionPortError,
    SessionPortErrorCode, SubmitTurn, project_durable_runs,
};
use po_client::server_access::agent_session::*;
use po_client::server_access::{
    protocol::{Capability, Request},
    ssh::{Access, new_key, public_line},
};
use po_server_runtime::ssh::{ServerIdentity, ServerSsh};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, atomic::AtomicUsize};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn capability_agent_enforcement_blocks_channel1_when_missing() {
    let temp = tempfile::tempdir().unwrap();
    let folders = Arc::new(TestFolders {
        root: crate::platform::paths::canonical_user_path(temp.path()).unwrap(),
        caps: Mutex::new(vec![Capability::Read, Capability::Write]),
        active: Mutex::new(true),
    });
    let executor = Arc::new(MockServerExecutor {
        calls: AtomicUsize::new(0),
        require_approval: false,
    });
    let service = Arc::new(AgentSessionService::new(executor));
    let (_host, access) = connect_pair(folders, Some(service)).await;

    // Channel 2 (`puppyone-files`) works with `Capability::Read`.
    assert!(access.files().await.is_ok());
    // Channel 1 (`puppyone-agent-session`) MUST be refused without `Capability::Agent`.
    let err = access.agent_session().await.err().expect("refused");
    assert_eq!(err.code, "folder_unavailable");
}

#[test]
fn workspace_fs_diff_discovers_shell_written_html_and_images_filters_code_and_deduplicates() {
    use super::artifact_discovery::{WorkspaceArtifactSnapshot, diff_turn_artifacts};
    use crate::agent::contract::session_port::{
        ArtifactKind, ArtifactSource, extract_explicit_markdown_artifact_paths,
    };

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
    std::fs::write(root.join("src/existing.rs"), "fn main() {}").unwrap();

    let before = WorkspaceArtifactSnapshot::capture(root);

    // Simulate Codex/Claude writing files via shell (`cat > demo.html`, `python plot.py`),
    // plus editing source code and noisy build/node_modules HTML that must be ignored.
    std::fs::create_dir_all(root.join("charts")).unwrap();
    std::fs::write(
        root.join("double-encryption.html"),
        "<!doctype html><html><head><title>二次加密互动演示</title></head><body>Demo</body></html>",
    )
    .unwrap();
    std::fs::write(root.join("charts/plot.png"), b"\x89PNG\r\n\x1a\nfake").unwrap();
    std::fs::write(root.join("src/main.rs"), "fn main() { println!(\"ok\"); }").unwrap();
    std::fs::write(
        root.join("node_modules/pkg/index.html"),
        "<html><title>Noise</title></html>",
    )
    .unwrap();

    let after = WorkspaceArtifactSnapshot::capture(root);
    let discovered =
        diff_turn_artifacts(&before, &after, "run-1", &std::collections::HashSet::new());
    assert_eq!(
        discovered.len(),
        2,
        "only HTML + PNG should surface, got {discovered:?}"
    );

    let html = discovered
        .iter()
        .find(|a| a.kind == ArtifactKind::Html)
        .expect("html artifact discovered");
    assert_eq!(
        html.source,
        ArtifactSource::WorkspacePath {
            relative_path: "double-encryption.html".into(),
        }
    );
    assert_eq!(html.title.as_deref(), Some("二次加密互动演示"));
    assert_eq!(html.created_by_tool.as_deref(), Some("workspace_fs_diff"));
    assert!(html.content_revision.is_some());

    let png = discovered
        .iter()
        .find(|a| a.kind == ArtifactKind::Image)
        .expect("png artifact discovered");
    assert_eq!(
        png.source,
        ArtifactSource::WorkspacePath {
            relative_path: "charts/plot.png".into(),
        }
    );

    // When the assistant explicitly linked double-encryption.html standalone in Markdown,
    // FS-diff deduplicates it so Chat never renders a second duplicate card!
    let excluded = extract_explicit_markdown_artifact_paths(
        "已生成演示：\n\n[打开 HTML 互动演示](./double-encryption.html)\n",
        Some(root),
    );
    let deduped = diff_turn_artifacts(&before, &after, "run-1", &excluded);
    assert_eq!(deduped.len(), 1);
    assert_eq!(deduped[0].kind, ArtifactKind::Image);

    // Turn 2 overwrites double-encryption.html with a different length -> revision changes!
    std::fs::write(
        root.join("double-encryption.html"),
        "<!doctype html><html><head><title>二次加密 v2</title></head><body>Updated longer content!</body></html>",
    )
    .unwrap();
    let after_turn2 = WorkspaceArtifactSnapshot::capture(root);
    let turn2 = diff_turn_artifacts(
        &after,
        &after_turn2,
        "run-2",
        &std::collections::HashSet::new(),
    );
    assert_eq!(turn2.len(), 1);
    assert_eq!(turn2[0].title.as_deref(), Some("二次加密 v2"));
    assert_ne!(turn2[0].content_revision, html.content_revision);
}

async fn connect_bridge_pair(folders: Arc<TestFolders>, bridge_dir: PathBuf) -> (ServerSsh, Access) {
    let ca = new_key();
    let host_key = new_key();
    let mut host = ServerSsh::new(
        Arc::new(ServerIdentity {
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            key: host_key.clone(),
        }),
        Arc::new(TestCa(ca.public_key().clone())),
        folders,
        None,
    );
    host.agent_bridge_dir = Some(bridge_dir);
    host.agent_sessions = None;

    let user = new_key();
    let cert = issue_cert(&ca, &user);
    let host_line = public_line(&host_key);
    let (a, b) = tokio::io::duplex(512 * 1024);
    let serve_host = host.clone();
    tokio::spawn(async move {
        serve_host.serve(a, FOLDER.into()).await;
    });
    let access = Access::connect(b, FOLDER, user, &cert, &host_line)
        .await
        .expect("Ed25519 cert login succeeds");
    (host, access)
}

async fn wait_for_bridge_files(dir: &std::path::Path) {
    let (socket, token) = bridge::paths(dir);
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while !socket.exists() || !token.exists() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "bridge socket/token not created in time"
        );
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bridge_forwards_channel1_roundtrip_and_preserves_socket_permissions() {
    use crate::agent::contract::dto::{Question, QuestionPrompt};
    use crate::agent::contract::session_port::{DurableRun, QuestionAnswerEntry, SessionSummary};
    use tokio::sync::watch;

    /// (session, question, answers) per resolved question.
    type Answered = Vec<(String, String, Vec<Vec<String>>)>;
    struct RichWindowExecutor {
        answered: Mutex<Answered>,
    }

    impl ServerAgentExecutor for RichWindowExecutor {
        fn providers(&self) -> Vec<ProviderCapability> {
            vec![ProviderCapability::from_catalog(
                "claude-code",
                "Claude Code",
                None,
                vec![],
                vec![],
            )]
        }

        fn execute(
            &self,
            ctx: ServerExecutionContext,
        ) -> Result<ServerExecutionOutput, SessionPortError> {
            Ok(ServerExecutionOutput {
                assistant_text: format!("Window ran: {}", ctx.turn.prompt_text()),
                tools: vec![],
                state: DurableRunState::Succeeded,
                error_code: None,
            })
        }

        fn list_sessions(
            &self,
            _folder_id: &str,
            _folder_root: Option<&std::path::Path>,
            _limit: usize,
        ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
            Ok(Some(vec![SessionSummary {
                id: "11111111-1111-4111-8111-111111111111".into(),
                title: Some("Local session on A".into()),
                provider_id: Some("claude-code".into()),
                updated_at: "2026-12-08T00:00:00Z".into(),
                ..Default::default()
            }]))
        }

        fn get_runs(
            &self,
            _folder_id: &str,
            _folder_root: Option<&std::path::Path>,
            session_id: &str,
        ) -> Result<Option<(Option<SessionSummary>, Vec<DurableRun>)>, SessionPortError> {
            if session_id == "11111111-1111-4111-8111-111111111111" {
                return Ok(Some((
                    None,
                    vec![DurableRun {
                        id: "turn-a-1".into(),
                        session_id: session_id.to_owned(),
                        prompt: "Deploy?".into(),
                        state: DurableRunState::Running,
                        questions: vec![Question {
                            request_id: "q-1".into(),
                            turn_id: "turn-a-1".into(),
                            questions: vec![QuestionPrompt {
                                header: "Target".into(),
                                question: "Which env?".into(),
                                multiple: false,
                                custom: true,
                                options: vec![],
                            }],
                            ..Default::default()
                        }],
                        ..Default::default()
                    }],
                )));
            }
            Ok(None)
        }

        fn prepare_session(
            &self,
            _folder_id: &str,
            _folder_root: Option<&std::path::Path>,
            _turn: &SubmitTurn,
        ) -> Result<Option<String>, SessionPortError> {
            Ok(Some("22222222-2222-4222-8222-222222222222".into()))
        }

        fn start_resolve_question(
            &self,
            _folder_id: &str,
            _folder_root: Option<&std::path::Path>,
            run_id: &str,
            request_id: &str,
            answers: Vec<Vec<String>>,
            _sink: ServerRunSink,
        ) -> Result<ServerExecutionMode, SessionPortError> {
            self.answered
                .lock()
                .unwrap()
                .push((run_id.to_owned(), request_id.to_owned(), answers));
            Ok(ServerExecutionMode::Streaming)
        }
    }

    let folder_dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(folder_dir.path()).unwrap();
    let state_dir = tempfile::tempdir().unwrap();
    let bridge_dir = state_dir.path().join("host-service");

    let executor = Arc::new(RichWindowExecutor {
        answered: Mutex::default(),
    });
    let service = Arc::new(AgentSessionService::new(executor.clone()));
    let expected_root = root.clone();
    let allow: BridgeAllow = Arc::new(move |fid, p| fid == FOLDER && p == expected_root);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let server_dir = bridge_dir.clone();
    let server_task = tokio::spawn(async move {
        serve_window_bridge(server_dir, service, allow, shutdown_rx)
            .await
            .unwrap();
    });
    wait_for_bridge_files(&bridge_dir).await;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let (sock, tok) = bridge::paths(&bridge_dir);
        assert_eq!(
            std::fs::metadata(&bridge_dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            std::fs::metadata(&sock).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::metadata(&tok).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    let folders = Arc::new(TestFolders {
        root: root.clone(),
        caps: Mutex::new(vec![Capability::Read, Capability::Write, Capability::Agent]),
        active: Mutex::new(true),
    });
    let (_host, access) = connect_bridge_pair(folders, bridge_dir.clone()).await;
    let client = access
        .agent_session()
        .await
        .expect("open bridged Channel 1");

    let caps = client.capabilities().await.expect("capabilities");
    assert!(caps.supports_questions);
    assert_eq!(caps.providers.len(), 1);
    assert_eq!(caps.providers[0].id, "claude-code");

    let listed = client.list_sessions(20).await.expect("list sessions");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "11111111-1111-4111-8111-111111111111");
    assert_eq!(listed[0].title.as_deref(), Some("Local session on A"));

    let runs = client
        .get_runs("11111111-1111-4111-8111-111111111111".into())
        .await
        .expect("get runs");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].questions.len(), 1);
    let proj = project_durable_runs(&runs, None);
    assert_eq!(proj.questions.len(), 1);
    assert_eq!(
        proj.presentation.as_ref().map(|p| p.phase.as_str()),
        Some("waiting")
    );

    let resolved = client
        .control(
            "turn-a-1".into(),
            SessionControlAction::ResolveQuestion {
                request_id: "q-1".into(),
                answers: vec![QuestionAnswerEntry {
                    question_id: "0".into(),
                    answers: vec!["staging".into()],
                }],
                rejected: false,
            },
        )
        .await
        .expect("resolve question");
    assert!(resolved.questions.is_empty());
    assert_eq!(
        executor.answered.lock().unwrap().as_slice(),
        &[(
            "turn-a-1".to_owned(),
            "q-1".to_owned(),
            vec![vec!["staging".to_owned()]]
        )]
    );

    let new_run = client
        .submit(SubmitTurn {
            request_id: "req-bridge-1".into(),
            parts: vec![InputPart::Text {
                text: "Hello through bridge".into(),
            }],
            ..Default::default()
        })
        .await
        .expect("submit through bridge");
    assert_eq!(new_run.session_id, "22222222-2222-4222-8222-222222222222");
    assert_eq!(new_run.state, DurableRunState::Succeeded);
    assert_eq!(new_run.assistant_text, "Window ran: Hello through bridge");

    // Shutting down Window bridge removes socket + token and switches future
    // Channel 1 opens to `app_not_running`.
    let _ = shutdown_tx.send(true);
    server_task.await.unwrap();
    let (sock, tok) = bridge::paths(&bridge_dir);
    assert!(!sock.exists());
    assert!(!tok.exists());

    // The local listener has exited, but the cached SSH client observes its
    // EOF asynchronously. Reopening before that point reuses the old channel.
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while client.is_open() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("Channel 1 did not close after the Window bridge stopped");

    let after_quit = access
        .agent_session()
        .await
        .expect("subsystem still opens to return structured app_not_running");
    let err = after_quit
        .list_sessions(10)
        .await
        .expect_err("window stopped -> app_not_running");
    assert_eq!(err.code, SessionPortErrorCode::AppNotRunning);
    assert_eq!(err.message, "app_not_running");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bridge_returns_app_not_running_when_window_absent_while_files_still_work() {
    let folder_dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(folder_dir.path()).unwrap();
    std::fs::write(root.join("README.md"), "hello from machine A").unwrap();
    let empty_state_dir = tempfile::tempdir().unwrap();

    let folders = Arc::new(TestFolders {
        root: root.clone(),
        caps: Mutex::new(vec![Capability::Read, Capability::Write, Capability::Agent]),
        active: Mutex::new(true),
    });
    let (_host, access) = connect_bridge_pair(folders, empty_state_dir.path().to_path_buf()).await;

    // Channel 1 reports `app_not_running` because Window is not listening.
    let client = access.agent_session().await.expect("open Channel 1");
    let err = client
        .list_sessions(10)
        .await
        .expect_err("should fail with app_not_running");
    assert_eq!(err.code, SessionPortErrorCode::AppNotRunning);
    assert_eq!(err.message, "app_not_running");

    // Channel 2 (`puppyone-files`) keeps working on the exact same SSH connection!
    let files = access.files().await.expect("open Channel 2");
    let read = files
        .request(&Request::Read {
            path: "README.md".into(),
        })
        .await
        .expect("Channel 2 reads README.md while Window is closed");
    let decoded = base64::Engine::decode(
        &base64::engine::general_purpose::STANDARD,
        read["content_base64"].as_str().unwrap_or_default(),
    )
    .expect("base64 content");
    assert_eq!(decoded, b"hello from machine A");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bridge_disconnects_immediately_when_agent_capability_revoked() {
    use tokio::sync::watch;

    struct HangingStreamExecutor;
    impl ServerAgentExecutor for HangingStreamExecutor {
        fn providers(&self) -> Vec<ProviderCapability> {
            vec![]
        }
        fn execute(
            &self,
            _ctx: ServerExecutionContext,
        ) -> Result<ServerExecutionOutput, SessionPortError> {
            unreachable!()
        }
        fn start_turn(
            &self,
            _ctx: ServerExecutionContext,
            _sink: ServerRunSink,
        ) -> Result<ServerExecutionMode, SessionPortError> {
            Ok(ServerExecutionMode::Streaming)
        }
    }

    let folder_dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(folder_dir.path()).unwrap();
    std::fs::write(root.join("notes.txt"), "still readable").unwrap();
    let state_dir = tempfile::tempdir().unwrap();
    let bridge_dir = state_dir.path().join("host-service");

    let service = Arc::new(AgentSessionService::new(Arc::new(
        HangingStreamExecutor,
    )));
    let allow: BridgeAllow = Arc::new(|_, _| true);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let server_dir = bridge_dir.clone();
    tokio::spawn(async move {
        let _ = serve_window_bridge(server_dir, service, allow, shutdown_rx).await;
    });
    wait_for_bridge_files(&bridge_dir).await;

    let folders = Arc::new(TestFolders {
        root: root.clone(),
        caps: Mutex::new(vec![Capability::Read, Capability::Write, Capability::Agent]),
        active: Mutex::new(true),
    });
    let (host, access) = connect_bridge_pair(folders.clone(), bridge_dir).await;
    let client = access
        .agent_session()
        .await
        .expect("open bridged Channel 1");
    let run = client
        .submit(SubmitTurn {
            request_id: "req-revoke-1".into(),
            parts: vec![InputPart::Text {
                text: "Start long task".into(),
            }],
            ..Default::default()
        })
        .await
        .expect("start streaming run");

    let poll_client = client.clone();
    let run_id = run.id.clone();
    let started = std::time::Instant::now();
    let poll_task = tokio::spawn(async move { poll_client.poll_events(run_id, 0).await });

    // Give PollEvents a moment to enter long-poll wait, then revoke Agent only.
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    *folders.caps.lock().unwrap() = vec![Capability::Read];
    host.enforce(FOLDER);

    let outcome = tokio::time::timeout(std::time::Duration::from_secs(2), poll_task)
        .await
        .expect("revocation must terminate bridged Channel 1 well before 15s long-poll")
        .unwrap();
    assert!(outcome.is_err(), "bridged poll must fail on revocation");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "disconnect took too long: {:?}",
        started.elapsed()
    );

    // Channel 2 files still works because Read capability remains active!
    let files = access.files().await.expect("Channel 2 still open");
    let read = files
        .request(&Request::Read {
            path: "notes.txt".into(),
        })
        .await
        .expect("read still allowed");
    let decoded = base64::Engine::decode(
        &base64::engine::general_purpose::STANDARD,
        read["content_base64"].as_str().unwrap_or_default(),
    )
    .expect("base64 content");
    assert_eq!(decoded, b"still readable");
    let _ = shutdown_tx.send(true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bridge_refuses_wrong_token_and_window_side_denied_folder() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::sync::watch;

    let folder_dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(folder_dir.path()).unwrap();
    let state_dir = tempfile::tempdir().unwrap();
    let bridge_dir = state_dir.path().join("host-service");

    let service = Arc::new(AgentSessionService::new(Arc::new(MockServerExecutor {
        calls: AtomicUsize::new(0),
        require_approval: false,
    })));
    // Window-side policy denies every folder (defense-in-depth P6).
    let allow: BridgeAllow = Arc::new(|_, _| false);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let server_dir = bridge_dir.clone();
    tokio::spawn(async move {
        let _ = serve_window_bridge(server_dir, service, allow, shutdown_rx).await;
    });
    wait_for_bridge_files(&bridge_dir).await;

    // 1. Direct local client presenting a forged token is dropped without welcome.
    let (sock, _) = bridge::paths(&bridge_dir);
    let mut raw = crate::platform::local_ipc::connect(&sock).await.unwrap();
    raw.write_all(
        format!(
            "{{\"type\":\"agent_bridge_hello\",\"token\":\"forged\",\"folderId\":\"{FOLDER}\",\"folderRoot\":\"{}\",\"capabilities\":[\"folder.agent\"]}}\n",
            root.display()
        )
        .as_bytes(),
    )
    .await
    .unwrap();
    raw.flush().await.unwrap();
    let mut line = String::new();
    let n = BufReader::new(&mut raw).read_line(&mut line).await.unwrap();
    assert_eq!(n, 0, "forged token must receive immediate EOF");

    // 2. Server presenting valid token for a folder denied by Window policy gets PermissionDenied.
    let folders = Arc::new(TestFolders {
        root,
        caps: Mutex::new(vec![Capability::Read, Capability::Write, Capability::Agent]),
        active: Mutex::new(true),
    });
    let (_host, access) = connect_bridge_pair(folders, bridge_dir).await;
    let client = access.agent_session().await.expect("open Channel 1");
    let err = client
        .list_sessions(10)
        .await
        .expect_err("window policy denial must surface PermissionDenied");
    assert_eq!(err.code, SessionPortErrorCode::PermissionDenied);
    let _ = shutdown_tx.send(true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn channel1_v2_ops_parity_across_local_unix_socket_and_ssh_loopback() {
    use crate::agent::contract::dto::{
        AccountState, LocalConnection, LocalConnectionsSnapshot, ReferenceKind, RuntimeAccount,
    };
    use crate::agent::contract::session_port::{
        BackgroundProcessInfo, BackgroundProcessOutput, BackgroundProcessState,
        CHANNEL1_PROTOCOL_VERSION, DurableRunState, DurableToolCall, ServerManagedComputeInfo,
        ServerModelConnectionInfo, ModelConnectionsRead, ProviderAccountStatus, ProviderModelInfo,
        RunEventKind, StageReferenceInput,
    };
    use base64::Engine as _;

    struct StreamingV2Executor {
        account_reads: Mutex<Vec<Option<String>>>,
        conn_refreshes: Mutex<Vec<bool>>,
    }

    impl ServerAgentExecutor for StreamingV2Executor {
        fn providers(&self) -> Vec<ProviderCapability> {
            vec![ProviderCapability::from_catalog_with_models(
                "codex",
                "Codex",
                Some("codex".into()),
                vec![ProviderModelInfo {
                    id: "gpt-5.4".into(),
                    display_name: Some("GPT-5.4".into()),
                    description: Some("Reasoning model".into()),
                    is_default: true,
                    reasoning_efforts: vec!["low".into(), "medium".into(), "high".into()],
                    default_reasoning_effort: Some("medium".into()),
                }],
                vec!["agent".into()],
            )]
        }

        fn execute(
            &self,
            ctx: ServerExecutionContext,
        ) -> Result<ServerExecutionOutput, SessionPortError> {
            Ok(ServerExecutionOutput {
                assistant_text: format!("ok: {}", ctx.turn.prompt_text()),
                tools: vec![],
                state: DurableRunState::Succeeded,
                error_code: None,
            })
        }

        fn start_turn(
            &self,
            ctx: ServerExecutionContext,
            sink: ServerRunSink,
        ) -> Result<ServerExecutionMode, SessionPortError> {
            let prompt = ctx.turn.prompt_text();
            if prompt.starts_with("stream:") {
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    sink.emit(RunEventKind::TextDelta {
                        delta: "chunk-1 ".into(),
                    });
                    sink.emit(RunEventKind::ToolStarted {
                        tool: DurableToolCall {
                            call_id: "call-push-1".into(),
                            name: "bash".into(),
                            state: "executing".into(),
                            ..Default::default()
                        },
                    });
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    sink.emit(RunEventKind::TextDelta {
                        delta: "chunk-2".into(),
                    });
                    sink.finish(DurableRunState::Succeeded, None);
                });
                return Ok(ServerExecutionMode::Streaming);
            }
            let outcome = self.execute(ctx);
            sink.complete_with_output(outcome);
            Ok(ServerExecutionMode::Completed)
        }

        fn list_model_connections(
            &self,
            _folder_id: &str,
            _folder_root: Option<&std::path::Path>,
            refresh: bool,
        ) -> Result<Option<ModelConnectionsRead>, SessionPortError> {
            self.conn_refreshes.lock().unwrap().push(refresh);
            Ok(Some(ModelConnectionsRead {
                revision: 7,
                connections: vec![ServerModelConnectionInfo {
                    id: "conn-1".into(),
                    name: "Local Ollama".into(),
                    driver: "ollama".into(),
                    source_kind: "local".into(),
                    managed: false,
                    endpoint: Some("http://127.0.0.1:11434/v1".into()),
                    default_model_id: Some("qwen3".into()),
                    models: vec!["qwen3".into()],
                    catalog_status: "ready".into(),
                    error_code: None,
                }],
                managed: ServerManagedComputeInfo {
                    payments_enabled: true,
                    signed_in: true,
                    available: true,
                    reason: "ready".into(),
                    error_code: None,
                    balance_micro_usd: Some(5_000_000),
                    trial_credit_micro_usd: 1_000_000,
                    pending: false,
                },
            }))
        }

        fn read_account(
            &self,
            _folder_id: &str,
            _folder_root: Option<&std::path::Path>,
            runtime_id: Option<&str>,
            _refresh: bool,
        ) -> Result<Option<ProviderAccountStatus>, SessionPortError> {
            self.account_reads
                .lock()
                .unwrap()
                .push(runtime_id.map(str::to_owned));
            Ok(Some(ProviderAccountStatus {
                runtime_id: runtime_id.map(str::to_owned),
                account: Some(AccountState {
                    account: Some(RuntimeAccount {
                        kind: "chatgpt".into(),
                        email: Some("dev@puppyone.ai".into()),
                        plan_type: Some("pro".into()),
                    }),
                    requires_openai_auth: false,
                    ..Default::default()
                }),
                local_connections: Some(LocalConnectionsSnapshot {
                    connections: vec![LocalConnection {
                        id: "codex".into(),
                        display_name: "Codex".into(),
                        installation: "installed".into(),
                        authentication: "authenticated".into(),
                        selectable: true,
                        ..Default::default()
                    }],
                    scanned_at: "2026-12-10T00:00:00Z".into(),
                    warnings: vec![],
                }),
            }))
        }
    }

    async fn exercise_transport(
        label: &str,
        client: RemoteAgentSessionClient,
        service: &AgentSessionService,
    ) -> (
        crate::agent::contract::session_port::MachineCapabilities,
        ModelConnectionsRead,
        ProviderAccountStatus,
        BackgroundProcessOutput,
        BackgroundProcessInfo,
        Vec<RunEventKind>,
    ) {
        // 1. Capabilities with protocol v2 + per-model reasoning efforts.
        let caps = client.capabilities().await.expect("capabilities");
        assert_eq!(
            caps.protocol_version, CHANNEL1_PROTOCOL_VERSION,
            "{label}: protocol_version must be v2"
        );
        assert!(caps.supports_protocol_v2(), "{label}: supports v2");
        assert!(
            caps.supports_op("subscribe_events"),
            "{label}: subscribe_events"
        );
        assert!(caps.supports_op("fork_session"), "{label}: fork_session");
        assert_eq!(
            caps.providers[0].efforts_for_model("gpt-5.4"),
            vec!["low", "medium", "high"],
            "{label}: per-model efforts"
        );
        assert_eq!(
            caps.providers[0]
                .default_effort_for_model("gpt-5.4")
                .as_deref(),
            Some("medium"),
            "{label}: default effort"
        );

        // 2. Session management: submit -> fork -> archive/unarchive -> compact -> delete.
        let run = client
            .submit(SubmitTurn {
                request_id: format!("req-base-{label}"),
                provider_id: Some("codex".into()),
                model_id: Some("gpt-5.4".into()),
                effort: Some("high".into()),
                parts: vec![InputPart::Text {
                    text: "Base session turn".into(),
                }],
                ..Default::default()
            })
            .await
            .expect("submit base");
        let base_sid = run.session_id.clone();

        let forked = client
            .fork_session(base_sid.clone(), None)
            .await
            .expect("fork session");
        assert_ne!(forked.id, base_sid, "{label}: forked gets new session id");
        assert!(
            forked.title.as_deref().unwrap_or("").contains("fork"),
            "{label}: forked title mentions fork"
        );
        let forked_runs = client
            .get_runs(forked.id.clone())
            .await
            .expect("forked runs");
        assert_eq!(forked_runs.len(), 1, "{label}: fork copies runs");

        assert!(
            client
                .archive_session(forked.id.clone(), true, false)
                .await
                .expect("archive"),
            "{label}: archive returns true"
        );
        let active_sessions = client.list_sessions(20).await.expect("active list");
        assert!(
            !active_sessions.iter().any(|s| s.id == forked.id),
            "{label}: archived session hidden by default"
        );
        let all_sessions = client
            .list_sessions_with_options(20, true)
            .await
            .expect("include archived");
        assert!(
            all_sessions.iter().any(|s| s.id == forked.id && s.archived),
            "{label}: archived session visible when include_archived=true"
        );
        assert!(
            !client
                .archive_session(forked.id.clone(), false, false)
                .await
                .expect("unarchive"),
            "{label}: unarchive returns archived=false"
        );
        let restored = client.list_sessions(20).await.expect("after unarchive");
        assert!(
            restored.iter().any(|s| s.id == forked.id && !s.archived),
            "{label}: unarchived session visible again"
        );

        assert!(
            client
                .compact_session(forked.id.clone())
                .await
                .expect("compact"),
            "{label}: compact succeeds"
        );
        let (deleted, _native) = client
            .delete_session(forked.id.clone(), false)
            .await
            .expect("delete");
        assert!(deleted, "{label}: delete returns true");
        let after_del = client
            .list_sessions_with_options(20, true)
            .await
            .expect("after delete");
        assert!(
            !after_del.iter().any(|s| s.id == forked.id),
            "{label}: deleted session removed"
        );

        // 3. File references: stage -> resolve workspace (+ traversal guard) -> revoke.
        let payload = base64::engine::general_purpose::STANDARD.encode(b"hello attachment");
        let staged = client
            .stage_references(
                "epoch-1".into(),
                vec![StageReferenceInput {
                    name: "notes.txt".into(),
                    mime_type: "text/plain".into(),
                    path: None,
                    data_base64: Some(payload),
                }],
            )
            .await
            .expect("stage references");
        assert_eq!(staged.len(), 1, "{label}: one staged ref");
        assert_eq!(staged[0].kind, ReferenceKind::StagedAttachment);
        let token = staged[0].token.clone().expect("staged token");

        let resolved = client
            .resolve_workspace_references(vec!["src/lib.rs".into()])
            .await
            .expect("resolve workspace refs");
        assert_eq!(resolved.len(), 1, "{label}: one resolved workspace ref");
        assert_eq!(resolved[0].kind, ReferenceKind::WorkspaceEntry);
        assert_eq!(resolved[0].relative_path.as_deref(), Some("src/lib.rs"));

        let traversal = client
            .resolve_workspace_references(vec!["../outside.txt".into()])
            .await
            .expect_err("path traversal must fail");
        assert_eq!(traversal.code, SessionPortErrorCode::InvalidInput);

        let revoked_count = client
            .revoke_references(vec![token])
            .await
            .expect("revoke references");
        assert_eq!(revoked_count, 1, "{label}: revoked 1 token");

        // 4. Model connections & provider account reads.
        let conns = client
            .list_model_connections(true)
            .await
            .expect("list model connections");
        assert_eq!(conns.revision, 7);
        assert_eq!(conns.connections.len(), 1);
        assert!(conns.managed.available);

        let acct = client
            .read_account(Some("codex".into()), false)
            .await
            .expect("read account");
        assert_eq!(acct.runtime_id.as_deref(), Some("codex"));
        assert_eq!(
            acct.account
                .as_ref()
                .and_then(|a| a.account.as_ref())
                .and_then(|a| a.email.as_deref()),
            Some("dev@puppyone.ai")
        );

        // 5. Background processes: register -> list -> read incremental output -> stop.
        let proc_id = format!("bg-{label}");
        service.register_background_process(
            FOLDER,
            BackgroundProcessInfo {
                id: proc_id.clone(),
                session_id: Some(base_sid.clone()),
                kind: Some("command".into()),
                command: "cargo watch".into(),
                pid: Some(4242),
                state: BackgroundProcessState::Running,
                started_at: "2026-12-10T00:00:00Z".into(),
                ..Default::default()
            },
            None,
        );
        service.append_background_process_output(FOLDER, &proc_id, "line-1\nline-2\n");
        let procs = client
            .list_background_processes(Some(base_sid.clone()))
            .await
            .expect("list bg procs");
        assert!(procs.iter().any(|p| p.id == proc_id));

        let out1 = client
            .read_background_process_output(proc_id.clone(), 0, 7)
            .await
            .expect("read bg output part 1");
        assert_eq!(out1.output, "line-1\n");
        let out2 = client
            .read_background_process_output(proc_id.clone(), out1.next_offset, 64)
            .await
            .expect("read bg output part 2");
        assert_eq!(out2.output, "line-2\n");

        let stopped = client
            .stop_background_process(proc_id.clone(), false)
            .await
            .expect("stop bg proc");
        assert_eq!(stopped.state, BackgroundProcessState::Killed);

        // 6. Push event subscription (zero polling) multiplexed with RPCs.
        let stream_run = client
            .submit(SubmitTurn {
                request_id: format!("req-stream-{label}"),
                session_id: Some(base_sid.clone()),
                provider_id: Some("codex".into()),
                parts: vec![InputPart::Text {
                    text: "stream: live push".into(),
                }],
                ..Default::default()
            })
            .await
            .expect("submit streaming run");
        let mut sub = client
            .subscribe_events(Some(stream_run.id.clone()), None, 0)
            .await
            .expect("subscribe events");
        assert!(sub.is_push, "{label}: v2 host uses push frames");

        // Concurrent RPC works seamlessly while push subscription is active.
        let _ = client.capabilities().await.expect("concurrent rpc");

        let mut pushed_kinds = Vec::new();
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
        while tokio::time::Instant::now() < deadline {
            let ev = tokio::time::timeout(std::time::Duration::from_secs(2), sub.events.recv())
                .await
                .expect("timely push event")
                .expect("stream open until terminal");
            let is_terminal = matches!(ev.kind, RunEventKind::Terminal { .. });
            pushed_kinds.push(ev.kind);
            if is_terminal {
                break;
            }
        }
        assert!(
            pushed_kinds
                .iter()
                .any(|k| matches!(k, RunEventKind::TextDelta { delta } if delta == "chunk-1 ")),
            "{label}: received pushed TextDelta chunk-1: {pushed_kinds:?}"
        );
        assert!(
            pushed_kinds
                .iter()
                .any(|k| matches!(k, RunEventKind::ToolStarted { .. })),
            "{label}: received pushed ToolStarted"
        );
        assert!(
            pushed_kinds
                .iter()
                .any(|k| matches!(k, RunEventKind::Terminal { .. })),
            "{label}: received pushed Terminal"
        );
        let removed = client
            .unsubscribe_events(sub.subscription_id)
            .await
            .expect("unsubscribe");
        assert!(removed, "{label}: unsubscribe removed active subscription");

        // Normalize bg process ids before parity comparison across transports.
        let mut norm_out = out2;
        norm_out.process_id = "bg-normalized".into();
        let mut norm_stopped = stopped;
        norm_stopped.id = "bg-normalized".into();
        norm_stopped.session_id = Some("sess-normalized".into());
        norm_stopped.updated_at = None;
        (caps, conns, acct, norm_out, norm_stopped, pushed_kinds)
    }

    let workspace_dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(workspace_dir.path()).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/lib.rs"), "pub fn hello() {}\n").unwrap();

    // Transport 1: Local Unix socket (`LocalChannel1Server` + `connect_local_socket`)
    let sock_dir = tempfile::tempdir().unwrap();
    let local_exec = Arc::new(StreamingV2Executor {
        account_reads: Mutex::default(),
        conn_refreshes: Mutex::default(),
    });
    let local_service = Arc::new(AgentSessionService::new(local_exec));
    let root_for_local = root.clone();
    let resolve_root: po_client::server_access::agent_session::server::RootResolver =
        Arc::new(move |fid| (fid == FOLDER).then(|| root_for_local.clone()));
    let allow: po_client::server_access::CapabilityCheck = Arc::new(|cap| cap == Capability::Agent);
    let local_server = local_socket::LocalChannel1Server::bind(
        sock_dir.path().to_path_buf(),
        local_service.clone(),
        resolve_root,
        allow,
    )
    .await
    .expect("bind local Channel 1 Unix socket");
    let local_client = local_socket::connect_local_socket(sock_dir.path(), FOLDER)
        .await
        .expect("connect local Channel 1 Unix socket");
    let local_res = exercise_transport("local", local_client, &local_service).await;
    local_server.stop().await;

    // Transport 2: Remote SSH loopback (`ServerSsh` `puppyone-agent-session` subsystem)
    let ssh_exec = Arc::new(StreamingV2Executor {
        account_reads: Mutex::default(),
        conn_refreshes: Mutex::default(),
    });
    let ssh_service = Arc::new(AgentSessionService::new(ssh_exec));
    let folders = Arc::new(TestFolders {
        root: root.clone(),
        caps: Mutex::new(vec![Capability::Read, Capability::Write, Capability::Agent]),
        active: Mutex::new(true),
    });
    let (_host, access) = connect_pair(folders, Some(ssh_service.clone())).await;
    let ssh_client = access
        .agent_session()
        .await
        .expect("open SSH loopback Channel 1");
    let ssh_res = exercise_transport("ssh", ssh_client, &ssh_service).await;

    // Verify byte-for-byte semantic parity between Local Unix socket and SSH loopback!
    assert_eq!(local_res.0, ssh_res.0, "capabilities parity");
    assert_eq!(local_res.1, ssh_res.1, "model connections parity");
    assert_eq!(local_res.2, ssh_res.2, "account status parity");
    assert_eq!(local_res.3, ssh_res.3, "bg output parity");
    assert_eq!(local_res.4, ssh_res.4, "bg stop parity");
    assert_eq!(
        local_res.5.len(),
        ssh_res.5.len(),
        "pushed event count parity"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn channel1_v2_client_negotiates_and_gracefully_degrades_against_v1_server() {
    use crate::agent::contract::session_port::{
        CHANNEL1_PROTOCOL_VERSION_V1, DurableRun, RunEvent, RunEventKind,
    };
    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    // Simulated legacy v1 Host: omits protocolVersion & supportedOps, rejects
    // any non-v1 op by closing (just like real v1 server.rs!), and supports
    // only the 7 v1 ops including PollEvents.
    let (client_stream, server_stream) = tokio::io::duplex(256 * 1024);
    tokio::spawn(async move {
        let (read, mut write) = tokio::io::split(server_stream);
        let mut reader = BufReader::new(read);
        let mut line = String::new();
        while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
            let frame: Value = serde_json::from_str(&line).unwrap();
            line.clear();
            let id = frame["id"].as_u64().unwrap();
            let op = frame["request"]["op"].as_str().unwrap_or("");
            let reply = match op {
                "capabilities" => json!({
                    "id": id,
                    "result": {
                        "kind": "capabilities",
                        "capabilities": {
                            "machineKind": "remote_host",
                            "providers": [{
                                "id": "codex",
                                "displayName": "Codex",
                                "models": ["o3"]
                            }],
                            "supportsApprovals": true,
                            "supportsDurableCursor": true
                        }
                    }
                }),
                "list_sessions" => json!({
                    "id": id,
                    "result": { "kind": "sessions", "sessions": [] }
                }),
                "poll_events" => {
                    let run_id = frame["request"]["run_id"].as_str().unwrap().to_owned();
                    let after_seq = frame["request"]["after_seq"].as_u64().unwrap_or(0);
                    let events = if after_seq == 0 {
                        vec![
                            RunEvent {
                                run_id: run_id.clone(),
                                seq: 1,
                                kind: RunEventKind::TextDelta {
                                    delta: "from v1 host".into(),
                                },
                            },
                            RunEvent {
                                run_id: run_id.clone(),
                                seq: 2,
                                kind: RunEventKind::Terminal {
                                    run: Box::new(DurableRun {
                                        id: run_id,
                                        session_id: "s-v1".into(),
                                        state: DurableRunState::Succeeded,
                                        sequence: 2,
                                        assistant_text: "from v1 host".into(),
                                        ..Default::default()
                                    }),
                                },
                            },
                        ]
                    } else {
                        vec![]
                    };
                    json!({
                        "id": id,
                        "result": { "kind": "events", "events": events }
                    })
                }
                // Any unknown v2 op would break a real legacy v1 server!
                _ => break,
            };
            let mut text = reply.to_string();
            text.push('\n');
            if write.write_all(text.as_bytes()).await.is_err() {
                break;
            }
        }
    });

    let client = RemoteAgentSessionClient::new(client_stream);
    let caps = client.capabilities().await.expect("v1 capabilities");
    assert_eq!(caps.protocol_version, CHANNEL1_PROTOCOL_VERSION_V1);
    assert!(!caps.supports_protocol_v2());

    // Calling v2 ops against a v1 host must return clean Unsupported WITHOUT
    // sending the unknown op over the wire or breaking the connection!
    assert_eq!(
        client
            .fork_session("s-v1".into(), None)
            .await
            .unwrap_err()
            .code,
        SessionPortErrorCode::Unsupported
    );
    assert_eq!(
        client
            .archive_session("s-v1".into(), true, false)
            .await
            .unwrap_err()
            .code,
        SessionPortErrorCode::Unsupported
    );
    assert_eq!(
        client.list_model_connections(false).await.unwrap_err().code,
        SessionPortErrorCode::Unsupported
    );
    assert_eq!(
        client
            .list_background_processes(None)
            .await
            .unwrap_err()
            .code,
        SessionPortErrorCode::Unsupported
    );

    // Connection MUST still be open and serving v1 ops!
    assert!(client.is_open());
    assert!(client.list_sessions(10).await.is_ok());

    // subscribe_run_events gracefully falls back from v2 push to v1 poll_events!
    let mut sub = client
        .subscribe_run_events("run-v1".into(), 0)
        .await
        .expect("v1 fallback subscription");
    assert!(!sub.is_push, "v1 host falls back to polling");
    let first = tokio::time::timeout(std::time::Duration::from_secs(2), sub.events.recv())
        .await
        .expect("first polled event")
        .expect("event present");
    assert!(matches!(first.kind, RunEventKind::TextDelta { delta } if delta == "from v1 host"));
    let second = tokio::time::timeout(std::time::Duration::from_secs(2), sub.events.recv())
        .await
        .expect("terminal polled event")
        .expect("event present");
    assert!(matches!(second.kind, RunEventKind::Terminal { .. }));
}

mod lifecycle {
    use super::protocol::{AgentSessionRequest as Request, AgentSessionResponse as Response};
    use super::*;
    use crate::agent::contract::session_port::{DurableRun, SessionSummary};
    use std::sync::atomic::Ordering;

    #[derive(Default)]
    struct Recorder {
        probes: AtomicUsize,
        stops: AtomicUsize,
        sinks: Mutex<Vec<ServerRunSink>>,
        history: Mutex<Option<Vec<DurableRun>>>,
    }

    impl ServerAgentExecutor for Recorder {
        fn providers(&self) -> Vec<ProviderCapability> {
            self.probes.fetch_add(1, Ordering::SeqCst);
            vec![]
        }
        fn execute(
            &self,
            _: ServerExecutionContext,
        ) -> Result<ServerExecutionOutput, SessionPortError> {
            unreachable!()
        }
        fn start_turn(
            &self,
            context: ServerExecutionContext,
            sink: ServerRunSink,
        ) -> Result<ServerExecutionMode, SessionPortError> {
            assert!(context.turn.computer().is_none_or(|r| r.intent.is_none()));
            self.sinks.lock().unwrap().push(sink);
            Ok(ServerExecutionMode::Streaming)
        }
        fn stop(&self, _: &str, _: &str, _: ServerRunSink) -> Result<(), SessionPortError> {
            self.stops.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn session_runtime(
            &self,
            _: &str,
            _: Option<&std::path::Path>,
            sid: &str,
        ) -> Result<Option<String>, SessionPortError> {
            Ok((sid == "s").then(|| "codex".to_owned()))
        }
        fn get_runs(
            &self,
            _: &str,
            _: Option<&std::path::Path>,
            _: &str,
        ) -> Result<Option<(Option<SessionSummary>, Vec<DurableRun>)>, SessionPortError> {
            Ok(self
                .history
                .lock()
                .unwrap()
                .clone()
                .map(|runs| (None, runs)))
        }
    }

    fn turn(id: &str) -> SubmitTurn {
        SubmitTurn {
            request_id: id.into(),
            session_id: Some("s".into()),
            provider_id: Some("codex".into()),
            parts: vec![InputPart::Text {
                text: "hello".into(),
            }],
            ..Default::default()
        }
    }

    fn submit(service: &AgentSessionService, folder: &str, id: &str) -> DurableRun {
        let Response::Run { run } = service
            .handle(folder, Request::Submit { turn: turn(id) })
            .unwrap()
        else {
            panic!()
        };
        run
    }

    #[test]
    fn automatic_directory_does_not_create_selections_or_enter_a_shared_turn() {
        use crate::agent::contract::session_port::{ComputerReference, SessionVisibility};
        use crate::agent::storage::chat_record_store::ChatRecordStore;
        let dir = tempfile::tempdir().unwrap();
        let home = crate::platform::paths::canonical_user_path(dir.path()).unwrap();
        let recorder = Arc::new(Recorder::default());
        let (local, _) = AgentSessionService::paired_owners(recorder.clone(), recorder.clone());
        let db = ChatRecordStore::open(home.join("chats.sqlite"));
        let local = local.with_fixture_directory(db, home.clone());
        let mut t = turn("discover");
        t.session_id = None;
        t.parts.push(InputPart::Computer(ComputerReference {
            directory: true,
            alias: "directory".into(),
            shell: Default::default(),
            intent: None,
            endpoint: home.join("po-turn-auto").to_string_lossy().into_owned(),
        }));
        let call = |r| local.handle_with_root("local", Some(home.clone()), r);
        let mut shared = t.clone();
        shared.visibility = Some(SessionVisibility::Project);
        assert!(call(Request::Submit { turn: shared }).is_err());
        let Response::Run { run } = call(Request::Submit { turn: t }).unwrap() else {
            panic!()
        };
        assert_eq!(
            call(Request::ChatComputers {
                session_id: run.session_id,
                update: None
            })
            .unwrap(),
            Response::ChatComputers { selections: vec![] }
        );
        recorder.sinks.lock().unwrap()[0].finish(DurableRunState::Succeeded, None);
    }

    #[test]
    fn chat_computer_survives_restart_but_not_detach_or_replay() {
        use crate::agent::contract::session_port::{
            ChatComputer, ComputerIntent, ComputerReference,
        };
        use crate::agent::storage::chat_record_store::ChatRecordStore;
        let dir = tempfile::tempdir().unwrap();
        let home = crate::platform::paths::canonical_user_path(dir.path()).unwrap();
        let other = home.join("other");
        std::fs::create_dir(&other).unwrap();
        let open = || {
            let recorder = Arc::new(Recorder::default());
            let (local, remote) =
                AgentSessionService::paired_owners(recorder.clone(), recorder.clone());
            let db = ChatRecordStore::open(home.join("chats.sqlite"));
            (
                local.with_fixture_directory(db.clone(), home.clone()),
                remote.with_fixture_directory(db, home.clone()),
                recorder,
            )
        };
        let selected = ChatComputer {
            account: "a".repeat(64),
            device: "b".into(),
            registration: "r1".into(),
            alias: "CNM".into(),
            reads: vec![("home".into(), 1)],
            commands: vec![("project".into(), 1)],
        };
        let send = |id: &str, explicit| {
            let mut t = turn(id);
            t.parts.push(InputPart::Computer(ComputerReference {
                directory: false,
                shell: Default::default(),
                alias: selected.alias.clone(),
                endpoint: home
                    .join(format!("po-turn-{id}"))
                    .to_string_lossy()
                    .into_owned(),
                intent: Some(Box::new(ComputerIntent {
                    selection: selected.clone(),
                    explicit,
                })),
            }));
            Request::Submit { turn: t }
        };
        let read = || Request::ChatComputer {
            session_id: "s".into(),
            remove: None,
        };
        let list = || Request::ChatComputers {
            session_id: "s".into(),
            update: None,
        };
        let clear = || Request::ChatComputer {
            session_id: "s".into(),
            remove: Some(selected.clone()),
        };
        let empty = Response::ChatComputer { selection: None };
        let pinned = Response::ChatComputer {
            selection: Some(selected.clone()),
        };
        {
            let (local, remote, recorder) = open();
            assert!(
                local
                    .capabilities()
                    .supported_ops
                    .iter()
                    .any(|op| op == "chat_computer")
            );
            assert!(
                !remote
                    .capabilities()
                    .supported_ops
                    .iter()
                    .any(|op| op == "chat_computer")
            );
            let call = |r| local.handle_with_root("local", Some(home.clone()), r);
            let auto = |id: &str| {
                let mut t = turn(id);
                t.parts.push(InputPart::Computer(ComputerReference {
                    directory: true,
                    shell: Default::default(),
                    alias: "directory".into(),
                    endpoint: home
                        .join(format!("po-turn-{id}"))
                        .to_string_lossy()
                        .into_owned(),
                    intent: None,
                }));
                Request::Submit { turn: t }
            };
            assert!(local.capabilities().supports_chat_directory());
            assert!(!remote.capabilities().supports_chat_directory());
            assert!(
                remote
                    .handle_with_root("ssh", Some(home.clone()), auto("denied"))
                    .is_err()
            );
            assert!(call(send("forged", false)).is_err());
            assert_eq!(call(read()).unwrap(), empty);
            assert!(call(send("one", true)).is_ok());
            assert!(call(auto("do-not-widen")).is_err());
            assert_eq!(call(read()).unwrap(), pinned);
            assert_eq!(
                local
                    .handle_with_root("local", Some(other.clone()), read())
                    .unwrap(),
                empty
            );
            assert_eq!(
                local.handle_with_root("local", Some(other), list()).unwrap(),
                Response::ChatComputers { selections: vec![] }
            );
            assert!(
                remote
                    .handle_with_root("ssh", Some(home.clone()), list())
                    .is_err()
            );
            assert!(
                remote
                    .handle_with_root("ssh", Some(home.clone()), read())
                    .is_err()
            );
            assert!(
                remote
                    .handle_with_root("ssh", Some(home.clone()), clear())
                    .is_err()
            );
            assert!(
                remote
                    .handle_with_root("ssh", Some(home.clone()), send("remote", true))
                    .is_err()
            );
            recorder.sinks.lock().unwrap()[0].finish(DurableRunState::Succeeded, None);
        }
        let (local, _, recorder) = open();
        let call = |r| local.handle_with_root("local", Some(home.clone()), r);
        assert_eq!(call(read()).unwrap(), pinned);
        assert_eq!(
            call(list()).unwrap(),
            Response::ChatComputers {
                selections: vec![selected.clone()]
            }
        );
        let receipt = call(send("two", false)).unwrap();
        recorder.sinks.lock().unwrap()[0].finish(DurableRunState::Succeeded, None);
        let mut old = selected.clone();
        old.registration = "old".into();
        assert!(
            call(Request::ChatComputer {
                session_id: "s".into(),
                remove: Some(old)
            })
            .is_err()
        );
        assert_eq!(call(read()).unwrap(), pinned);
        assert_eq!(call(clear()).unwrap(), empty);
        let Response::Run { run: first } = receipt else {
            panic!()
        };
        let Response::Run { run: replay } = call(send("two", false)).unwrap() else {
            panic!()
        };
        assert_eq!(first.id, replay.id);
        assert!(call(send("three", false)).is_err());
        // A late edit from a second window cannot restore a detached peer.
        let edit = |expected, next| Request::ChatComputers {
            session_id: "s".into(),
            update: Some(crate::agent::contract::session_port::ChatComputerUpdate {
                expected,
                next,
            }),
        };
        let other = ChatComputer {
            device: "c".into(),
            alias: "Ding".into(),
            ..selected.clone()
        };
        let both = vec![selected.clone(), other.clone()];
        assert_eq!(
            call(edit(vec![], both.clone())).unwrap(),
            Response::ChatComputers {
                selections: both.clone()
            }
        );
        let (reopened, _, _) = open();
        assert_eq!(
            reopened.handle_with_root("local", Some(home.clone()), list()).unwrap(),
            Response::ChatComputers { selections: both.clone() }
        );
        assert!(call(read()).is_err());
        assert!(call(clear()).is_err());
        assert_eq!(
            call(edit(both.clone(), vec![other.clone()])).unwrap(),
            Response::ChatComputers {
                selections: vec![other.clone()]
            }
        );
        assert!(call(edit(both, vec![selected.clone()])).is_err());
        assert!(call(send("detached", false)).is_err());
        call(edit(vec![other], vec![])).unwrap();
        assert_eq!(call(read()).unwrap(), empty);
        assert_eq!(recorder.sinks.lock().unwrap().len(), 1);
    }

    #[test]
    fn submission_and_replay_never_probe_inventory() {
        let r = Arc::new(Recorder::default());
        let service = AgentSessionService::new(r.clone());
        let one = submit(&service, "f", "one");
        assert_eq!(submit(&service, "f", "one").id, one.id);
        assert_eq!(r.sinks.lock().unwrap().len(), 1);
        assert_eq!(r.probes.load(Ordering::SeqCst), 0);
        service.capabilities();
        assert_eq!(r.probes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn request_is_bound_to_the_entire_intent_and_run_ids_are_unique_across_folders() {
        let service = AgentSessionService::new(Arc::new(Recorder::default()));
        let first = submit(&service, "f", "one");
        for changed in [
            SubmitTurn {
                session_id: Some("other".into()),
                ..turn("one")
            },
            SubmitTurn {
                model_id: Some("other".into()),
                ..turn("one")
            },
            SubmitTurn {
                provider_id: Some("pi".into()),
                ..turn("one")
            },
        ] {
            assert!(
                matches!(service.handle("f", Request::Submit {turn:changed}), Err(e) if e.code == SessionPortErrorCode::Conflict)
            );
        }
        assert_ne!(submit(&service, "g", "one").id, first.id);
    }

    #[test]
    fn stop_is_a_request_until_core_confirms_the_actual_result() {
        let r = Arc::new(Recorder::default());
        let service = AgentSessionService::new(r.clone());
        let one = submit(&service, "f", "one");
        let stop = || Request::Control {
            run_id: one.id.clone(),
            action: SessionControlAction::Stop,
        };
        assert!(service.handle("g", stop()).is_err());
        for _ in 0..2 {
            let Response::Run { run } = service.handle("f", stop()).unwrap() else {
                panic!()
            };
            assert!(run.stop_requested && run.state.is_active());
        }
        assert!(r.sinks.lock().unwrap()[0].finish(DurableRunState::Succeeded, None));
        let Response::Run { run } = service.handle("f", stop()).unwrap() else {
            panic!()
        };
        assert_eq!(run.state, DurableRunState::Succeeded);
        assert_eq!(r.stops.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn stale_history_cannot_revive_a_finished_run_or_drop_an_unbound_run() {
        let r = Arc::new(Recorder::default());
        let service = AgentSessionService::new(r.clone());
        let one = submit(&service, "f", "one");
        let two = submit(&service, "f", "two");
        r.sinks.lock().unwrap()[0].finish(DurableRunState::Stopped, None);
        *r.history.lock().unwrap() = Some(vec![one]);
        let Response::Runs { runs, .. } = service
            .handle(
                "f",
                Request::GetRuns {
                    session_id: "s".into(),
                },
            )
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(runs[0].state, DurableRunState::Stopped);
        assert_eq!(runs[1].id, two.id);
    }

    #[test]
    fn concurrent_retries_reserve_one_run_before_session_creation() {
        let r = Arc::new(Recorder::default());
        let service = AgentSessionService::new(r.clone());
        let barrier = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            let threads: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        barrier.wait();
                        submit(&service, "f", "retry").id
                    })
                })
                .collect();
            let ids: std::collections::HashSet<_> =
                threads.into_iter().map(|t| t.join().unwrap()).collect();
            assert_eq!(ids.len(), 1);
        });
        assert_eq!(r.sinks.lock().unwrap().len(), 1);
    }

    #[test]
    fn histories_never_alias_native_turn_ids_across_sessions() {
        let recorder = Arc::new(Recorder::default());
        let service = AgentSessionService::new(recorder.clone());
        for session in ["s-1", "s-2", "s-1"] {
            *recorder.history.lock().unwrap() = Some(vec![DurableRun {
                id: "turn-1".into(),
                session_id: session.into(),
                state: DurableRunState::Succeeded,
                ..Default::default()
            }]);
            let result = service.handle(
                "f",
                Request::GetRuns {
                    session_id: session.into(),
                },
            );
            if session == "s-2" {
                assert!(matches!(result, Err(e) if e.code == SessionPortErrorCode::Conflict));
            } else {
                let Response::Runs { runs, .. } = result.unwrap() else {
                    panic!()
                };
                assert_eq!(runs[0].session_id, session);
            }
        }
    }
}

#[test]
fn personal_projects_page_legacy_catalog_chats_but_never_trust_a_layout_alone() {
    use super::protocol::{AgentSessionRequest, AgentSessionResponse};
    use crate::agent::contract::chat_directory::ProjectEdit;
    use crate::agent::contract::session_port::SessionSummary;
    use crate::agent::storage::chat_record_store::ChatRecordStore;
    struct Legacy;
    impl ServerAgentExecutor for Legacy {
        fn providers(&self) -> Vec<ProviderCapability> {
            panic!("no Agent discovery")
        }
        fn execute(
            &self,
            _: ServerExecutionContext,
        ) -> Result<ServerExecutionOutput, SessionPortError> {
            panic!("no Agent startup")
        }
        fn list_sessions(
            &self,
            _: &str,
            root: Option<&std::path::Path>,
            limit: usize,
        ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
            assert_eq!(root.unwrap().file_name().unwrap(), "source");
            assert_eq!(limit, 0);
            Ok(Some(
                (0..103)
                    .map(|n| SessionSummary {
                        id: format!("old-{n}"),
                        provider_id: Some("claude".into()),
                        ..Default::default()
                    })
                    .collect(),
            ))
        }
    }
    let temp = tempfile::tempdir().unwrap();
    let home = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let root = home.join("source");
    std::fs::create_dir(&root).unwrap();
    let store = ChatRecordStore::open(home.join("chats.sqlite"));
    let edits = (0..104)
        .map(|i| {
            (
                (root.to_string_lossy().to_string(), format!("old-{i}")),
                true,
            )
        })
        .collect();
    po_client::server_access::connections::runtime()
        .block_on(store.sync_directory(edits, 0))
        .unwrap();
    let (_, remote) = AgentSessionService::paired_owners(Arc::new(Legacy), Arc::new(Legacy));
    let remote = remote.with_fixture_directory(store, home.clone());
    let page = |offset, revision, edits| {
        remote.handle_with_root(
            "grant",
            Some(home.clone()),
            AgentSessionRequest::ProjectDirectory {
                offset,
                revision,
                edits,
            },
        )
    };
    let AgentSessionResponse::Projects { directory, next } =
        page(0, String::new(), vec![]).unwrap()
    else {
        panic!()
    };
    assert_eq!(next, 100);
    assert_eq!(directory.projects[0].name, "source");
    assert_eq!(directory.sessions.len(), 100);
    let AgentSessionResponse::Projects {
        directory: tail,
        next: 0,
    } = page(next, directory.revision.clone(), vec![]).unwrap()
    else {
        panic!()
    };
    assert_eq!(tail.sessions.len(), 3);
    assert_eq!(directory.revision, tail.revision);
    let assign = |id: &str| ProjectEdit::Assign {
        session: id.to_owned(),
        project: None,
    };
    assert!(page(0, String::new(), vec![assign("old-103")]).is_err());
    let id = uuid::Uuid::new_v4().to_string();
    page(
        0,
        String::new(),
        vec![
            ProjectEdit::Create {
                id: id.clone(),
                name: "Review".into(),
            },
            ProjectEdit::Assign {
                session: "old-10".into(),
                project: Some(id),
            },
        ],
    )
    .unwrap();
    assert_eq!(
        page(next, directory.revision, vec![]).unwrap_err().code,
        SessionPortErrorCode::Conflict
    );
}

#[test]
fn guest_project_directory_preserves_exact_history_without_owner_access() {
    use super::protocol::{AgentSessionRequest as Request, AgentSessionResponse as Response};
    use crate::agent::contract::chat_directory::ProjectEdit;
    use crate::agent::contract::session_port::SessionSummary;
    struct Guest(PathBuf);
    impl ServerAgentExecutor for Guest {
        fn providers(&self) -> Vec<ProviderCapability> {
            vec![]
        }
        fn execute(
            &self,
            _: ServerExecutionContext,
        ) -> Result<ServerExecutionOutput, SessionPortError> {
            panic!("reading a folder cannot start an Agent")
        }
        fn list_sessions(
            &self,
            id: &str,
            root: Option<&std::path::Path>,
            limit: usize,
        ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
            assert_eq!(id, "grant");
            assert_eq!(root, Some(self.0.as_path()));
            assert_eq!(limit, 0);
            Ok(Some(vec![SessionSummary {
                id: "saved".into(),
                owner_user_id: Some("private-owner-id".into()),
                owner_name: Some("private-owner-name".into()),
                provider_id: Some("codex".into()),
                ..Default::default()
            }]))
        }
    }
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let executor = Arc::new(Guest(root.clone()));
    let guest = AgentSessionService::new_guest(executor.clone());
    let read = |edits| Request::ProjectDirectory {
        edits,
        offset: 0,
        revision: String::new(),
    };
    let folder = Some(root.clone());
    let Response::Projects { directory, next: 0 } = guest
        .handle_with_root("grant", folder.clone(), read(vec![]))
        .unwrap()
    else {
        panic!()
    };
    assert!(directory.is_single_folder() && directory.has_valid_membership());
    assert_eq!(directory.sessions[0].id, "saved");
    assert!(directory.sessions[0].owner_user_id.is_none());
    assert!(directory.sessions[0].owner_name.is_none());
    assert!(
        !serde_json::to_string(&directory)
            .unwrap()
            .contains("private-owner-")
    );
    assert!(!guest.uses_saved_workspaces());
    assert!(guest.project_changes(Some(&root)).is_none());
    assert!(guest.handle_with_root("grant", None, read(vec![])).is_err());
    assert!(
        guest
            .handle_with_root(
                "grant",
                Some(crate::platform::paths::home_dir()),
                read(vec![])
            )
            .is_err()
    );
    assert!(
        guest
            .handle_with_root(
                "grant",
                folder.clone(),
                read(vec![ProjectEdit::Remove { id: "group".into() }])
            )
            .is_err()
    );
    assert!(
        guest
            .handle_with_root(
                "grant",
                folder.clone(),
                Request::LocalDirectory {
                    edits: vec![],
                    after: 0
                }
            )
            .is_err()
    );
    // An unconfigured or cloud endpoint does not gain a directory by default.
    let disabled = AgentSessionService::new(executor);
    assert_eq!(
        disabled
            .handle_with_root("grant", folder, read(vec![]))
            .unwrap_err()
            .code,
        SessionPortErrorCode::Unsupported
    );
}

#[test]
fn folder_project_directory_paginates_after_filtering_and_rejects_mixed_snapshots() {
    use super::protocol::{AgentSessionRequest, AgentSessionResponse};
    use crate::agent::contract::session_port::SessionSummary;
    use crate::agent::storage::chat_record_store::ChatRecordStore;
    use std::sync::atomic::{AtomicBool, Ordering};
    struct Directory(AtomicBool);
    impl ServerAgentExecutor for Directory {
        fn providers(&self) -> Vec<ProviderCapability> {
            Vec::new()
        }
        fn execute(
            &self,
            _: ServerExecutionContext,
        ) -> Result<ServerExecutionOutput, SessionPortError> {
            panic!("listing must never run the Agent")
        }
        fn list_sessions(
            &self,
            folder: &str,
            _: Option<&std::path::Path>,
            limit: usize,
        ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
            assert!(folder.starts_with("chat:"));
            assert_eq!(limit, 0);
            Ok(Some(
                (0..103)
                    .map(|i| SessionSummary {
                        id: format!("chat-{i:03}"),
                        history_only: i == 0 || (i == 1 && self.0.load(Ordering::Relaxed)),
                        archived: i >= 101,
                        ..Default::default()
                    })
                    .collect(),
            ))
        }
    }
    let source = Arc::new(Directory(AtomicBool::new(false)));
    let temp = tempfile::tempdir().unwrap();
    let home = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let folder = home.join("only-this");
    std::fs::create_dir(&folder).unwrap();
    let (_, service) = AgentSessionService::paired_owners(source.clone(), source.clone());
    let service =
        service.with_fixture_directory(ChatRecordStore::open(home.join("chats.sqlite")), home);
    let page = |offset, revision| {
        service.handle_with_root(
            "grant",
            Some(folder.clone()),
            AgentSessionRequest::ProjectDirectory {
                edits: vec![],
                offset,
                revision,
            },
        )
    };
    let AgentSessionResponse::Projects { directory, next } = page(0, String::new()).unwrap() else {
        panic!()
    };
    assert!(directory.is_single_folder());
    assert_eq!(directory.sessions.len(), 100);
    assert_eq!(next, 100);
    let AgentSessionResponse::Projects {
        directory: tail,
        next: 0,
    } = page(next, directory.revision.clone()).unwrap()
    else {
        panic!()
    };
    assert!(tail.projects.is_empty());
    assert_eq!(tail.sessions.len(), 1);
    assert!(tail.sessions[0].history_only && tail.sessions[0].project_id.is_none());
    source.0.store(true, Ordering::Relaxed);
    assert_eq!(
        page(next, directory.revision).unwrap_err().code,
        SessionPortErrorCode::Conflict
    );
}
