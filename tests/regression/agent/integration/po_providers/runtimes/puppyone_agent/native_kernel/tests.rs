use super::*;

#[test]
fn a_prompt_streams_through_the_kernel_and_settles() {
    let (workspace, data) = directories();
    run_local(async move {
        let (model, complete) = scripted(vec![Step::Reply(
            vec![("reasoning", "Thinking."), ("text", "Hel"), ("text", "lo")],
            Completion {
                reasoning: "Thinking.".into(),
                ..text("Hello")
            },
        )]);
        let generation = Rc::new(RefCell::new("g1".to_string()));
        let persisted: Events = Rc::default();
        let (adapter, events) = adapter_reporting(
            &root(&workspace),
            data.path(),
            complete,
            generation,
            persisted.clone(),
        );
        let inspection = adapter.inspect().await.unwrap().to_value();
        assert_eq!(inspection["models"][0]["model"], route());
        assert_eq!(inspection["account"]["requiresRuntimeSetup"], false);
        let session = adapter
            .create_session(crate::agent::runtime::adapter_commands::command(
                json!({ "model": route() }),
            ))
            .await
            .unwrap()
            .to_value();
        assert!(session["providerSessionId"].is_string());
        assert_eq!(session["model"], route());
        let turn = adapter
            .start_turn(crate::agent::runtime::adapter_commands::command(
                json!({ "prompt": "Hello", "model": route() }),
            ))
            .await
            .unwrap();
        let completed = until(&events, "turn.completed").await;
        assert_eq!(completed["turnId"], serde_json::json!(turn.turn_id));
        // The saved session confirms its native persistence (`sessionFile`).
        for _ in 0..200 {
            if !persisted.borrow().is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert_eq!(
            persisted.borrow()[0]["providerSessionId"],
            session["providerSessionId"]
        );
        let all = events.borrow().clone();
        let deltas: Vec<&str> = all
            .iter()
            .filter(|e| e["type"] == "assistant.delta")
            .filter_map(|e| e["payload"]["delta"].as_str())
            .collect();
        assert_eq!(deltas, ["Hel", "lo"]);
        let answer = all
            .iter()
            .find(|e| e["type"] == "assistant.completed")
            .unwrap();
        assert_eq!(answer["payload"]["text"], "Hello");
        // The answer completes the item its deltas streamed into.
        let streamed = all.iter().find(|e| e["type"] == "assistant.delta").unwrap();
        assert_eq!(answer["itemId"], streamed["itemId"]);
        assert!(kinds(&events).contains(&"reasoning.summary.delta".to_string()));
        assert!(kinds(&events).contains(&"usage.updated".to_string()));
        let context = model.contexts.borrow()[0].clone();
        assert_eq!(context[0]["role"], "system");
        assert_eq!(context[1], json!({ "role": "user", "content": "Hello" }));
        adapter.dispose().await.unwrap();
    });
}

#[test]
fn a_write_waits_for_approval_and_reports_its_change() {
    let (workspace, data) = directories();
    let project = root(&workspace);
    let target = project.join("notes.md");
    run_local(async move {
        let (model, complete) = scripted(vec![
            Step::Reply(
                vec![],
                call(
                    "call-1",
                    "write",
                    json!({ "path": "notes.md", "content": "hi\n" }),
                ),
            ),
            Step::Reply(vec![("text", "Done")], text("Done")),
        ]);
        let generation = Rc::new(RefCell::new("g1".to_string()));
        let (adapter, events) = adapter(&project, data.path(), complete, generation);
        adapter
            .create_session(crate::agent::runtime::adapter_commands::command(
                json!({ "model": route() }),
            ))
            .await
            .unwrap();
        let turn = adapter
            .start_turn(crate::agent::runtime::adapter_commands::command(
                json!({ "prompt": "Write notes", "model": route() }),
            ))
            .await
            .unwrap();
        let approval = until(&events, "approval.requested").await;
        assert_eq!(approval["payload"]["kind"], "file-change");
        assert_eq!(approval["payload"]["toolName"], "write");
        assert!(
            !project.join("notes.md").exists(),
            "nothing runs before approval"
        );
        adapter
            .resolve_approval(crate::agent::runtime::adapter_commands::command(json!({
                "requestId": approval["payload"]["requestId"],
                "decision": "accept",
                "turnId": serde_json::json!(turn.turn_id),
            })))
            .await
            .unwrap();
        until(&events, "turn.completed").await;
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "hi\n");
        let all = events.borrow().clone();
        let tool = all.iter().find(|e| e["type"] == "tool.completed").unwrap();
        assert_eq!(tool["payload"]["kind"], "file-change");
        assert_eq!(tool["payload"]["status"], "completed");
        assert!(
            tool["payload"]["changes"]
                .as_array()
                .is_some_and(|c| !c.is_empty())
        );
        // The second round saw the tool's receipt.
        let second = model.contexts.borrow()[1].clone();
        assert_eq!(second[2]["tool_calls"][0]["id"], "call-1");
        assert_eq!(second[3]["role"], "tool");
        adapter.dispose().await.unwrap();
    });
}

#[test]
fn a_declined_command_never_runs_and_a_path_outside_the_project_ends_the_prompt() {
    let (workspace, data) = directories();
    let project = root(&workspace);
    run_local(async move {
        let (model, complete) = scripted(vec![
            Step::Reply(
                vec![],
                call("call-1", "bash", json!({ "command": "touch ran" })),
            ),
            Step::Reply(
                vec![],
                call("call-2", "read", json!({ "path": "../secret" })),
            ),
            Step::Reply(vec![("text", "unreachable")], text("unreachable")),
        ]);
        let generation = Rc::new(RefCell::new("g1".to_string()));
        let (adapter, events) = adapter(&project, data.path(), complete, generation);
        adapter
            .create_session(crate::agent::runtime::adapter_commands::command(
                json!({ "model": route() }),
            ))
            .await
            .unwrap();
        let turn = adapter
            .start_turn(crate::agent::runtime::adapter_commands::command(
                json!({ "prompt": "Go", "model": route() }),
            ))
            .await
            .unwrap();
        let approval = until(&events, "approval.requested").await;
        assert_eq!(approval["payload"]["kind"], "command");
        adapter
            .resolve_approval(crate::agent::runtime::adapter_commands::command(json!({
                "requestId": approval["payload"]["requestId"],
                "decision": "decline",
                "turnId": serde_json::json!(turn.turn_id),
            })))
            .await
            .unwrap();
        until(&events, "turn.completed").await;
        assert!(!project.join("ran").exists());
        let failed: Vec<Value> = events
            .borrow()
            .iter()
            .filter(|e| e["type"] == "tool.completed")
            .map(|e| e["payload"]["status"].clone())
            .collect();
        assert_eq!(failed, ["failed", "failed"]);
        assert_eq!(
            model.contexts.borrow().len(),
            2,
            "the blocked path ended the prompt"
        );
        adapter.dispose().await.unwrap();
    });
}

#[test]
fn interrupting_a_turn_settles_it_as_interrupted() {
    let (workspace, data) = directories();
    run_local(async move {
        let (_, complete) = scripted(vec![Step::Hang]);
        let generation = Rc::new(RefCell::new("g1".to_string()));
        let (adapter, events) = adapter(&root(&workspace), data.path(), complete, generation);
        adapter
            .create_session(crate::agent::runtime::adapter_commands::command(
                json!({ "model": route() }),
            ))
            .await
            .unwrap();
        let turn = adapter
            .start_turn(crate::agent::runtime::adapter_commands::command(
                json!({ "prompt": "Wait", "model": route() }),
            ))
            .await
            .unwrap();
        until(&events, "turn.started").await;
        adapter
            .interrupt_turn(crate::agent::runtime::adapter_commands::command(
                json!({ "turnId": serde_json::json!(turn.turn_id) }),
            ))
            .await
            .unwrap();
        let interrupted = until(&events, "turn.interrupted").await;
        assert_eq!(interrupted["turnId"], serde_json::json!(turn.turn_id));
        adapter.dispose().await.unwrap();
    });
}

#[test]
fn a_saved_session_reopens_with_its_history_and_a_missing_one_is_unavailable() {
    let (workspace, data) = directories();
    let project = root(&workspace);
    run_local(async move {
        let (_, complete) = scripted(vec![Step::Reply(vec![("text", "Hi")], text("Hi"))]);
        let generation = Rc::new(RefCell::new("g1".to_string()));
        let (first, events) = adapter(&project, data.path(), complete, generation.clone());
        let session = first
            .create_session(crate::agent::runtime::adapter_commands::command(
                json!({ "model": route() }),
            ))
            .await
            .unwrap()
            .to_value();
        first
            .start_turn(crate::agent::runtime::adapter_commands::command(
                json!({ "prompt": "Hello", "model": route() }),
            ))
            .await
            .unwrap();
        until(&events, "turn.completed").await;
        first.dispose().await.unwrap();

        let (_, complete) = scripted(vec![]);
        let (second, _) = adapter(&project, data.path(), complete, generation.clone());
        let resumed = second
            .resume_session(crate::agent::runtime::adapter_commands::command(
                json!({ "threadId": session["providerSessionId"], "model": route() }),
            ))
            .await
            .unwrap()
            .to_value();
        assert_eq!(resumed["providerSessionId"], session["providerSessionId"]);
        let history = second.read_history_result().await.unwrap();
        let events = history["events"].as_array().unwrap();
        assert_eq!(events[0]["type"], "turn.started");
        assert_eq!(events[0]["payload"]["prompt"], "Hello");
        assert!(
            events
                .iter()
                .any(|e| e["type"] == "assistant.completed" && e["payload"]["text"] == "Hi")
        );
        second.dispose().await.unwrap();

        let (_, complete) = scripted(vec![]);
        let (third, _) = adapter(&project, data.path(), complete, generation);
        let missing = third
            .resume_session(crate::agent::runtime::adapter_commands::command(
                json!({ "threadId": "00000000-0000-4000-8000-0000000000ff", "model": route() }),
            ))
            .await
            .unwrap_err();
        assert!(
            missing.is("AGENT_PROVIDER_SESSION_UNAVAILABLE"),
            "{missing:?}"
        );
        third.dispose().await.unwrap();
    });
}

#[test]
fn the_catalog_groups_compute_models_and_a_changed_connection_revokes_its_lease() {
    let compute = |model: &str| ModelConnection {
        id: "00000000-0000-4000-8000-0000000000aa".into(),
        name: "PuppyOne".into(),
        endpoint: "https://api.example/ai".into(),
        model: model.into(),
        generation: "managed-1".into(),
        managed: true,
        ..Default::default()
    };
    let catalog = connection_catalog(&[connection("g1"), compute("a/one"), compute("b/two")]);
    assert_eq!(catalog["connections"].as_array().unwrap().len(), 2);
    assert_eq!(
        catalog["catalogs"][1]["models"].as_array().unwrap().len(),
        2
    );
    assert_eq!(catalog["connections"][1]["sourceKind"], "managed");
    run_local(async {
        let generation = Rc::new(RefCell::new("g1".to_string()));
        let port = port(generation.clone());
        let lease = port.acquire(Some(route())).await.unwrap();
        assert_eq!(lease["configuration"]["selectedModelId"], "qwen3");
        assert!(lease["configuration"].get("apiKey").is_none());
        let id = lease["leaseId"].as_str().unwrap().to_string();
        port.validate(id.clone(), Some(route())).await.unwrap();
        *generation.borrow_mut() = "g2".into();
        let changed = port.validate(id, Some(route())).await.unwrap_err();
        assert!(changed.is("MODEL_BINDING_CHANGED"), "{changed:?}");
    });
}

#[test]
fn chat_context_replays_reasoning_content_and_details_across_tool_turns() {
    let cwd = Path::new("/tmp/project");
    let messages = vec![
        json!({ "role": "user", "content": [{"type": "text", "text": "Inspect file"}] }),
        json!({
            "role": "assistant",
            "reasoning_content": "Let me read README.md first.",
            "content": [
                { "type": "thinking", "thinking": "Let me read README.md first." },
                { "type": "toolCall", "id": "call_1", "name": "read", "arguments": { "path": "README.md" } }
            ]
        }),
        json!({
            "role": "toolResult",
            "toolCallId": "call_1",
            "content": [{ "type": "text", "text": "# Hello" }]
        }),
        json!({
            "role": "assistant",
            "reasoning_details": [
                { "type": "reasoning.text", "id": "r1", "index": 0, "text": "Saw hello", "signature": "sig" }
            ],
            "content": [
                { "type": "toolCall", "id": "call_2", "name": "ls", "arguments": {} }
            ]
        }),
        json!({
            "role": "toolResult",
            "toolCallId": "call_2",
            "content": [{ "type": "text", "text": "README.md" }]
        }),
    ];
    let ctx = super::super::turn::chat_context(cwd, &messages);
    assert_eq!(ctx[2]["role"], "assistant");
    assert_eq!(ctx[2]["reasoning_content"], "Let me read README.md first.");
    assert_eq!(ctx[4]["role"], "assistant");
    assert_eq!(ctx[4]["reasoning_details"][0]["signature"], "sig");
}

#[test]
fn publish_to_git_requires_explicit_approval_without_session_allow_and_blocks_flag_injection() {
    let tools_schema = super::super::tools::schema();
    let entry = tools_schema
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["function"]["name"] == "publish_to_git")
        .expect("publish_to_git tool must be declared in schema");
    assert!(entry["function"]["parameters"]["properties"]["message"].is_object());

    let (workspace, _) = directories();
    let project = root(&workspace);
    match super::super::tools::policy(
        &project,
        "call-pub-1",
        "publish_to_git",
        &json!({"message": "Ship changes"}),
    ) {
        super::super::tools::Policy::Confirm(req) => {
            assert_eq!(req["toolName"], "publishtogit");
            assert_eq!(req["kind"], "git-publish");
            assert_eq!(req["allowSession"], false);
        }
        _ => panic!("publish_to_git must always require confirmation"),
    }

    // Flag / ref injection in remote or branch must be terminated before approval.
    for bad in [
        json!({"remote": "--upload-pack=sh"}),
        json!({"branch": "../evil"}),
        json!({"branch": "main;rm -rf /"}),
    ] {
        assert!(
            matches!(
                super::super::tools::policy(&project, "call-bad", "publish_to_git", &bad),
                super::super::tools::Policy::Terminate(_)
            ),
            "expected Terminate for {bad}"
        );
    }
}

#[test]
fn publish_to_git_commits_and_pushes_local_repo_after_approval_and_skips_when_denied() {
    use std::process::Command;

    let bare = tempfile::tempdir().unwrap();
    assert!(
        Command::new("git")
            .args(["init", "--bare"])
            .arg(bare.path())
            .status()
            .unwrap()
            .success()
    );
    let (workspace, data) = directories();
    let project = root(&workspace);
    let run_git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(&project)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    run_git(&["init", "-b", "main"]);
    run_git(&["config", "user.email", "test@puppyone.local"]);
    run_git(&["config", "user.name", "PuppyOne Test"]);
    run_git(&["remote", "add", "origin", bare.path().to_str().unwrap()]);
    std::fs::write(project.join("init.txt"), "v1\n").unwrap();
    run_git(&["add", "-A"]);
    run_git(&["commit", "-m", "init"]);
    run_git(&["push", "-u", "origin", "main"]);
    let before_head = run_git(&["rev-parse", "HEAD"]);

    // Dirty file waiting to be published.
    std::fs::write(project.join("report.md"), "published from host\n").unwrap();

    let prev = super::super::tools::set_git_publisher(None);
    run_local(async {
        // 1. Denied publish -> remote stays at before_head.
        let (_, deny_complete) = scripted(vec![
            Step::Reply(
                vec![],
                call(
                    "pub-deny",
                    "publish_to_git",
                    json!({"message": "Should not ship"}),
                ),
            ),
            Step::Reply(vec![], text("Understood, did not publish.")),
        ]);
        let generation = Rc::new(RefCell::new("g1".to_string()));
        let (first, events) = adapter(&project, data.path(), deny_complete, generation.clone());
        first
            .create_session(crate::agent::runtime::adapter_commands::command(
                json!({"model": route()}),
            ))
            .await
            .unwrap();
        let turn = first
            .start_turn(crate::agent::runtime::adapter_commands::command(
                json!({"prompt": "Publish", "model": route()}),
            ))
            .await
            .unwrap()
            .to_value();
        let approval = until(&events, "approval.requested").await;
        first
            .resolve_approval(crate::agent::runtime::adapter_commands::command(json!({
                "requestId": approval["payload"]["requestId"],
                "decision": "decline",
                "turnId": turn["turnId"],
            })))
            .await
            .unwrap();
        until(&events, "turn.completed").await;
        first.dispose().await.unwrap();

        let remote_after_deny = String::from_utf8_lossy(
            &Command::new("git")
                .args([
                    "--git-dir",
                    bare.path().to_str().unwrap(),
                    "rev-parse",
                    "refs/heads/main",
                ])
                .output()
                .unwrap()
                .stdout,
        )
        .trim()
        .to_string();
        assert_eq!(remote_after_deny, before_head);

        // 2. Approved publish -> commits and pushes to bare remote.
        let (_, allow_complete) = scripted(vec![
            Step::Reply(
                vec![],
                call(
                    "pub-ok",
                    "publish_to_git",
                    json!({"message": "Ship report"}),
                ),
            ),
            Step::Reply(vec![], text("Published.")),
        ]);
        let (second, events2) = adapter(&project, data.path(), allow_complete, generation);
        second
            .create_session(crate::agent::runtime::adapter_commands::command(
                json!({"model": route()}),
            ))
            .await
            .unwrap();
        let turn2 = second
            .start_turn(crate::agent::runtime::adapter_commands::command(
                json!({"prompt": "Publish now", "model": route()}),
            ))
            .await
            .unwrap()
            .to_value();
        let approval2 = until(&events2, "approval.requested").await;
        assert_eq!(approval2["payload"]["title"], "Publish changes to Git");
        assert!(
            !approval2["payload"]["availableDecisions"]
                .as_array()
                .is_some_and(|decisions| decisions.iter().any(|d| d == "acceptForSession"))
        );
        second
            .resolve_approval(crate::agent::runtime::adapter_commands::command(json!({
                "requestId": approval2["payload"]["requestId"],
                "decision": "accept",
                "turnId": turn2["turnId"],
            })))
            .await
            .unwrap();
        until(&events2, "turn.completed").await;
        second.dispose().await.unwrap();

        let remote_after_allow = String::from_utf8_lossy(
            &Command::new("git")
                .args([
                    "--git-dir",
                    bare.path().to_str().unwrap(),
                    "rev-parse",
                    "refs/heads/main",
                ])
                .output()
                .unwrap()
                .stdout,
        )
        .trim()
        .to_string();
        assert_ne!(remote_after_allow, before_head);
    });
    super::super::tools::set_git_publisher(prev);
}

#[test]
fn the_desktop_tool_exists_only_where_a_launcher_offers_a_driver() {
    let named = |schema: Value| -> Vec<String> {
        let tools = schema.as_array().unwrap().iter();
        tools
            .map(|tool| tool["function"]["name"].as_str().unwrap().to_string())
            .collect()
    };
    let without = named(super::super::tools::schema());
    let mut with = named(super::super::tools::schema_with(true));
    assert!(!without.contains(&"computer".to_string()));
    assert_eq!(with.pop().unwrap(), "computer");
    assert_eq!(with, without);
}

#[test]
fn one_session_approval_covers_the_desktop_but_not_the_shell() {
    let (workspace, _) = directories();
    let project = root(&workspace);
    let ask = |name: &str, input: Value| match super::super::tools::policy(
        &project, "call-1", name, &input,
    ) {
        super::super::tools::Policy::Confirm(request) => request,
        _ => panic!("{name} must ask first"),
    };
    let click = ask(
        "computer",
        json!({ "action": "click", "arguments": { "pid": 7 } }),
    );
    let typed = ask("computer", json!({ "action": "type_text" }));
    let shell = ask("bash", json!({ "command": "computer" }));
    assert_eq!(click["title"], "Operate this computer's desktop");
    assert_eq!(click["description"], r#"click {"pid":7}"#);
    assert_eq!(click["reason"], click["description"]);
    assert_eq!(click["allowSession"], true);
    assert_eq!(click["scopeKey"], typed["scopeKey"]);
    assert_ne!(click["scopeKey"], shell["scopeKey"]);
}

#[cfg(unix)]
#[test]
fn desktop_arguments_reach_the_driver_without_a_shell() {
    use std::os::unix::fs::PermissionsExt as _;
    let (workspace, _) = directories();
    let project = root(&workspace);
    let driver = project.join("driver");
    std::fs::write(&driver, "#!/bin/sh\nprintf '%s|' \"$@\"\n").unwrap();
    std::fs::set_permissions(&driver, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let run = |input: Value| super::super::tools::operate(&driver, &project, &input, &cancel);
    assert_eq!(
        run(json!({ "action": "type_text", "arguments": { "text": "say \"hi\"; $(id) 你好" } }))
            .unwrap(),
        r#"call|type_text|{"text":"say \"hi\"; $(id) 你好","session":"agent"}|"#
    );
    assert_eq!(
        run(json!({ "action": "list_windows", "arguments": { "session": "own" } })).unwrap(),
        r#"call|list_windows|{"session":"own"}|"#
    );
    assert_eq!(
        run(json!({ "action": "get_guide" })).unwrap(),
        r#"call|--text|get_guide|{"session":"agent"}|"#
    );
    std::fs::write(&driver, "#!/bin/sh\necho '{ \"steps\": [{ \"tree\": \"[0] Save\", \"screenshot_png_b64\": \"iVBOR\" }] }'\n").unwrap();
    assert_eq!(
        run(json!({ "action": "get_window_state" })).unwrap(),
        r#"{"steps":[{"tree":"[0] Save"}]}"#,
        "image bytes never reach a text result"
    );
    for bad in [
        json!({}),
        json!({ "action": "--socket" }),
        json!({ "action": "click", "arguments": "pid" }),
    ] {
        assert!(run(bad).is_err());
    }
}
