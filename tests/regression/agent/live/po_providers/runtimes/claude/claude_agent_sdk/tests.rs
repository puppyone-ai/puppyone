use super::*;

/// The real Claude Code CLI's initialization handshake (no inference).
#[test]
fn claude_agent_sdk_live_initialization_handshake() {
    run_local(async {
        let executable = std::env::var("CLAUDE_CODE_EXECUTABLE").unwrap_or_else(|_| {
            String::from_utf8(
                std::process::Command::new("sh")
                    .args(["-lc", "command -v claude"])
                    .output()
                    .unwrap()
                    .stdout,
            )
            .unwrap()
            .trim()
            .to_string()
        });
        let controller = crate::agent::runtime::tasks::Canceller::new();
        let mut options = base_options();
        options.env = None;
        options.cwd = Some(std::env::temp_dir().to_string_lossy().into_owned());
        options.path_to_claude_code_executable = Some(executable);
        options.abort_controller = Some(controller.clone());
        options.can_use_tool = Some(allow_everything());
        options.system_prompt = Some(SystemPrompt::Preset {
            preset: "claude_code".into(),
            append: None,
        });
        let channel = ClaudeMessageChannel::new(Rc::new(|_| {}));
        let query = query(Rc::new(channel), options).unwrap();
        let initialized = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            query.initialization_result(),
        )
        .await
        .unwrap()
        .unwrap();
        let models = initialized["models"].as_array().map_or(0, Vec::len);
        let commands = initialized["commands"].as_array().map_or(0, Vec::len);
        println!(
            "models={models} commands={commands} account-keys={:?}",
            initialized["account"]
                .as_object()
                .map(|a| a.keys().cloned().collect::<Vec<_>>())
        );
        assert!(models > 0);
        controller.cancel(crate::agent::domain::agent_error::AgentError::new("done"));
        query.close();
    });
}

/// Writes this SDK's session-helper results for `CLAUDE_SDK_PARITY_DIR` to
/// `CLAUDE_SDK_PARITY_OUT`, for comparison with the official SDK.
#[test]
fn claude_agent_sdk_parity_dump() {
    let dir = std::env::var("CLAUDE_SDK_PARITY_DIR").unwrap();
    let out = std::env::var("CLAUDE_SDK_PARITY_OUT").unwrap();
    let root = super::super::sessions::claude_config_dir();
    let options = ListSessionsOptions {
        dir: Some(dir.clone()),
        limit: Some(8),
        offset: Some(1),
        include_worktrees: None,
    };
    let page = list_sessions(&root, &options);
    let all = list_sessions(
        &root,
        &ListSessionsOptions {
            dir: Some(dir.clone()),
            ..Default::default()
        },
    );
    let details: Vec<Value> = page
        .iter()
        .map(|session| {
            let id = session["sessionId"].as_str().unwrap();
            json!({
                "info": get_session_info(&root, id, Some(&dir)),
                "messages": get_session_messages(&root, id, &SessionMessagesOptions {
                    dir: Some(dir.clone()),
                    limit: Some(1_000),
                    ..Default::default()
                }),
            })
        })
        .collect();
    std::fs::write(
        out,
        serde_json::to_string(&json!({ "page": page, "all": all, "details": details })).unwrap(),
    )
    .unwrap();
}
