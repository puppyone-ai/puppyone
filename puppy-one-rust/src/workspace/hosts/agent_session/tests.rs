//! End-to-end real `russh` Ed25519-certificate loopback tests for Channel 1
//! (`puppyone-agent-session`) multiplexed alongside Channel 2 (`puppyone-files`).
use super::test_harness::*;
use super::*;
use crate::agent::contract::session_port::{
    DurableRunState, InputPart, ProviderCapability, SessionControlAction, SessionPortError,
    SessionPortErrorCode, SubmitTurn, project_durable_runs,
};
use crate::workspace::hosts::{
    protocol::{Capability, Request},
    ssh::{Access, HostIdentity, HostSsh, new_key, public_line},
};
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
    let executor = Arc::new(MockHostExecutor {
        calls: AtomicUsize::new(0),
        require_approval: false,
    });
    let service = Arc::new(HostAgentSessionService::new(executor));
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

async fn connect_bridge_pair(folders: Arc<TestFolders>, bridge_dir: PathBuf) -> (HostSsh, Access) {
    let ca = new_key();
    let host_key = new_key();
    let mut host = HostSsh::new(
        Arc::new(HostIdentity {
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

    impl HostAgentExecutor for RichWindowExecutor {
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
            ctx: HostExecutionContext,
        ) -> Result<HostExecutionOutput, SessionPortError> {
            Ok(HostExecutionOutput {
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
        ) -> Result<Option<Vec<DurableRun>>, SessionPortError> {
            if session_id == "11111111-1111-4111-8111-111111111111" {
                return Ok(Some(vec![DurableRun {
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
                }]));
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
            _sink: HostRunSink,
        ) -> Result<HostExecutionMode, SessionPortError> {
            self.answered
                .lock()
                .unwrap()
                .push((run_id.to_owned(), request_id.to_owned(), answers));
            Ok(HostExecutionMode::Streaming)
        }
    }

    let folder_dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(folder_dir.path()).unwrap();
    let state_dir = tempfile::tempdir().unwrap();
    let bridge_dir = state_dir.path().join("host-service");

    let executor = Arc::new(RichWindowExecutor {
        answered: Mutex::default(),
    });
    let service = Arc::new(HostAgentSessionService::new(executor.clone()));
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
    impl HostAgentExecutor for HangingStreamExecutor {
        fn providers(&self) -> Vec<ProviderCapability> {
            vec![]
        }
        fn execute(
            &self,
            _ctx: HostExecutionContext,
        ) -> Result<HostExecutionOutput, SessionPortError> {
            unreachable!()
        }
        fn start_turn(
            &self,
            _ctx: HostExecutionContext,
            _sink: HostRunSink,
        ) -> Result<HostExecutionMode, SessionPortError> {
            Ok(HostExecutionMode::Streaming)
        }
    }

    let folder_dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(folder_dir.path()).unwrap();
    std::fs::write(root.join("notes.txt"), "still readable").unwrap();
    let state_dir = tempfile::tempdir().unwrap();
    let bridge_dir = state_dir.path().join("host-service");

    let service = Arc::new(HostAgentSessionService::new(Arc::new(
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

    let service = Arc::new(HostAgentSessionService::new(Arc::new(MockHostExecutor {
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

    // 2. Host presenting valid token for a folder denied by Window policy gets PermissionDenied.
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
