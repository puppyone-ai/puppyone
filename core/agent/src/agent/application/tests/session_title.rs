//! End-to-end integration tests for conversation title lifecycle:
//! provisional prompt cleaning, low-signal Turn 1 deferral + Turn 2 refinement,
//! async AI summarization, native runtime title precedence/race safety,
//! resume placeholder protection, and silent degradation on failure.
use super::harness::{
    FakeAdapter, HarnessOptions, create_sender, create_service_harness, run, settle,
};
use crate::agent::application::agent_service::AgentService;
use crate::agent::application::session::title_summarizer::SessionTitleSummarizer;
use crate::agent::domain::session_title::TitleSummaryInput;
use crate::agent::runtime::sender::Sender;
use futures_util::future::LocalBoxFuture;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;
use tokio::sync::oneshot;

struct ScriptedSummarizer {
    inputs: Rc<RefCell<Vec<TitleSummaryInput>>>,
    replies: RefCell<VecDeque<Option<String>>>,
}

impl ScriptedSummarizer {
    fn new(replies: Vec<Option<String>>) -> (Rc<Self>, Rc<RefCell<Vec<TitleSummaryInput>>>) {
        let inputs = Rc::new(RefCell::new(Vec::new()));
        let summarizer = Rc::new(Self {
            inputs: inputs.clone(),
            replies: RefCell::new(replies.into()),
        });
        (summarizer, inputs)
    }
}

impl SessionTitleSummarizer for ScriptedSummarizer {
    fn summarize(&self, input: TitleSummaryInput) -> LocalBoxFuture<'static, Option<String>> {
        self.inputs.borrow_mut().push(input);
        let reply = self.replies.borrow_mut().pop_front().flatten();
        Box::pin(async move { reply })
    }
}

struct GatedSummarizer {
    inputs: Rc<RefCell<Vec<TitleSummaryInput>>>,
    gate: RefCell<Option<oneshot::Receiver<Option<String>>>>,
}

/// The summarizer, the inputs it saw, and the gate that releases its answer.
type GatedParts = (
    Rc<GatedSummarizer>,
    Rc<RefCell<Vec<TitleSummaryInput>>>,
    oneshot::Sender<Option<String>>,
);

impl GatedSummarizer {
    fn new() -> GatedParts {
        let inputs = Rc::new(RefCell::new(Vec::new()));
        let (tx, rx) = oneshot::channel();
        let summarizer = Rc::new(Self {
            inputs: inputs.clone(),
            gate: RefCell::new(Some(rx)),
        });
        (summarizer, inputs, tx)
    }
}

impl SessionTitleSummarizer for GatedSummarizer {
    fn summarize(&self, input: TitleSummaryInput) -> LocalBoxFuture<'static, Option<String>> {
        self.inputs.borrow_mut().push(input);
        let rx = self.gate.borrow_mut().take();
        Box::pin(async move {
            match rx {
                Some(rx) => rx.await.ok().flatten(),
                None => None,
            }
        })
    }
}

fn attach_and_ack(service: &AgentService, sender: &Sender, session_id: &str) -> Value {
    let attached = service
        .attach_session(sender, &json!({ "sessionId": session_id }), "/workspace")
        .unwrap();
    let sub_id = attached["subscriptionId"].as_str().unwrap();
    let stream_id = attached["snapshot"]["control"]["streamId"]
        .as_str()
        .unwrap();
    let rev = attached["snapshot"]["control"]["revision"]
        .as_i64()
        .unwrap();
    service
        .acknowledge_session(
            sender,
            &json!({
                "sessionId": session_id,
                "subscriptionId": sub_id,
                "streamId": stream_id,
                "revision": rev,
            }),
            "/workspace",
        )
        .unwrap();
    attached
}

fn current_title(service: &AgentService, sender: &Sender, session_id: &str) -> String {
    let attached = service
        .attach_session(sender, &json!({ "sessionId": session_id }), "/workspace")
        .unwrap();
    let sub_id = attached["subscriptionId"].as_str().unwrap().to_owned();
    let title = attached["snapshot"]["session"]["title"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    let _ = service.detach_session(
        sender,
        &json!({ "sessionId": session_id, "subscriptionId": sub_id }),
        "/workspace",
    );
    title
}

fn configure_sequential_turns(adapter: &Rc<FakeAdapter>) {
    let counter = Rc::new(std::cell::Cell::new(0u32));
    let emit = adapter.emitter();
    adapter.always("startTurn", move |_| {
        let n = counter.get() + 1;
        counter.set(n);
        let turn_id = format!("turn-{n}");
        emit(json!({
            "type": "turn.started",
            "providerSessionId": "thread-1",
            "turnId": turn_id,
            "payload": { "status": "running" },
        }));
        Box::pin(async move { Ok(json!({ "turnId": turn_id })) })
    });
}

fn complete_turn(adapter: &FakeAdapter, turn_id: &str, assistant_text: &str) {
    adapter.emit(json!({
        "type": "assistant.completed",
        "providerSessionId": "thread-1",
        "turnId": turn_id,
        "itemId": format!("msg-{turn_id}"),
        "payload": { "text": assistant_text },
    }));
    adapter.emit(json!({
        "type": "turn.completed",
        "providerSessionId": "thread-1",
        "turnId": turn_id,
        "payload": { "status": "completed" },
    }));
}

#[test]
fn substantive_first_turn_shows_clean_provisional_title_then_promotes_to_async_ai_summary() {
    run(async {
        let (summarizer, calls) =
            ScriptedSummarizer::new(vec![Some("标题：「修复深色输入框背景对比度」".into())]);
        let harness = create_service_harness(HarnessOptions {
            title_summarizer: Some(summarizer),
            title_grace_override: Some(Duration::ZERO),
            default_provider_title: Some("Codex session".into()),
            ..Default::default()
        });
        let (sender, frames) = create_sender(1);
        let created = harness
            .service
            .create_session(&sender, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        let session_id = created["session"]["id"].as_str().unwrap().to_owned();
        attach_and_ack(&harness.service, &sender, &session_id);
        let adapter = harness.adapter(0);
        configure_sequential_turns(&adapter);

        harness
            .service
            .start_turn(
                &sender,
                &json!({
                    "sessionId": session_id,
                    "prompt": "```css\n.input {}\n```\n## 请帮我把深色模式下的聊天输入框背景提亮一点，现在太暗看不清在哪里输入了",
                }),
                None,
            )
            .await
            .unwrap();

        let provisional = current_title(&harness.service, &sender, &session_id);
        assert!(
            provisional.starts_with("请帮我把深色模式"),
            "provisional title should skip code fence & markdown: {provisional:?}"
        );
        assert!(
            provisional.ends_with('…'),
            "long provisional title should truncate cleanly: {provisional:?}"
        );

        complete_turn(
            &adapter,
            "turn-1",
            "我已经在 agent_theme.rs 中提亮了深色输入框底色。",
        );
        settle().await;

        assert_eq!(calls.borrow().len(), 1);
        assert_eq!(calls.borrow()[0].turns.len(), 1);
        assert_eq!(
            current_title(&harness.service, &sender, &session_id),
            "修复深色输入框背景对比度"
        );
        assert!(
            frames
                .borrow()
                .iter()
                .any(|f| f["session"]["title"] == "修复深色输入框背景对比度"),
            "live feed must deliver updated session title to UI"
        );
    });
}

#[test]
fn low_signal_first_turn_defers_summary_until_substantive_second_turn() {
    run(async {
        let (summarizer, calls) = ScriptedSummarizer::new(vec![Some("排查 OAuth 刷新死锁".into())]);
        let harness = create_service_harness(HarnessOptions {
            title_summarizer: Some(summarizer),
            title_grace_override: Some(Duration::ZERO),
            default_provider_title: Some("Codex session".into()),
            ..Default::default()
        });
        let (sender, _) = create_sender(2);
        let created = harness
            .service
            .create_session(&sender, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        let session_id = created["session"]["id"].as_str().unwrap().to_owned();
        let adapter = harness.adapter(0);
        configure_sequential_turns(&adapter);

        // Turn 1: bare "?" + brief greeting reply -> must NOT invoke LLM summarizer yet.
        harness
            .service
            .start_turn(
                &sender,
                &json!({ "sessionId": session_id, "prompt": "?" }),
                None,
            )
            .await
            .unwrap();
        complete_turn(&adapter, "turn-1", "你好，请问有什么可以帮你？");
        settle().await;
        assert_eq!(
            calls.borrow().len(),
            0,
            "low-signal Turn 1 must defer summarization without burning an LLM call"
        );
        assert_eq!(current_title(&harness.service, &sender, &session_id), "?");

        // Turn 2: real task arrives -> provisional upgrades immediately, then AI summarizes using both turns.
        harness
            .service
            .start_turn(
                &sender,
                &json!({
                    "sessionId": session_id,
                    "prompt": "帮我排查一下 OAuth token 刷新时的死锁问题",
                }),
                None,
            )
            .await
            .unwrap();
        assert_ne!(
            current_title(&harness.service, &sender, &session_id),
            "?",
            "substantive Turn 2 should upgrade low-signal provisional title immediately"
        );

        complete_turn(
            &adapter,
            "turn-2",
            "我检查了 refresh 队列，定位到互斥锁重入导致的死锁。",
        );
        settle().await;

        assert_eq!(calls.borrow().len(), 1);
        assert_eq!(calls.borrow()[0].turns.len(), 2);
        assert_eq!(
            current_title(&harness.service, &sender, &session_id),
            "排查 OAuth 刷新死锁"
        );
    });
}

#[test]
fn native_runtime_title_during_grace_window_cancels_fallback_summarizer() {
    run(async {
        let (summarizer, calls) = ScriptedSummarizer::new(vec![Some("Should Never Run".into())]);
        let harness = create_service_harness(HarnessOptions {
            title_summarizer: Some(summarizer),
            title_grace_override: Some(Duration::from_millis(30)),
            default_provider_title: Some("Codex session".into()),
            ..Default::default()
        });
        let (sender, _) = create_sender(3);
        let created = harness
            .service
            .create_session(&sender, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        let session_id = created["session"]["id"].as_str().unwrap().to_owned();
        let adapter = harness.adapter(0);
        configure_sequential_turns(&adapter);

        harness
            .service
            .start_turn(
                &sender,
                &json!({ "sessionId": session_id, "prompt": "Refactor sidebar typography" }),
                None,
            )
            .await
            .unwrap();
        complete_turn(
            &adapter,
            "turn-1",
            "Migrated right sidebar typography to theme::ty().",
        );

        // Native runtime pushes its own summary inside the grace window.
        adapter.emit(json!({
            "type": "session.updated",
            "providerSessionId": "thread-1",
            "payload": { "title": "Sidebar typography theme migration" },
        }));
        tokio::time::sleep(Duration::from_millis(60)).await;
        settle().await;

        assert_eq!(
            calls.borrow().len(),
            0,
            "fallback summarizer must cancel itself when native runtime title arrives in grace window"
        );
        assert_eq!(
            current_title(&harness.service, &sender, &session_id),
            "Sidebar typography theme migration"
        );
    });
}

#[test]
fn native_runtime_title_arriving_while_summarizer_in_flight_wins_without_stale_overwrite() {
    run(async {
        let (summarizer, calls, release) = GatedSummarizer::new();
        let harness = create_service_harness(HarnessOptions {
            title_summarizer: Some(summarizer),
            title_grace_override: Some(Duration::ZERO),
            default_provider_title: Some("Codex session".into()),
            ..Default::default()
        });
        let (sender, _) = create_sender(4);
        let created = harness
            .service
            .create_session(&sender, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        let session_id = created["session"]["id"].as_str().unwrap().to_owned();
        let adapter = harness.adapter(0);
        configure_sequential_turns(&adapter);

        harness
            .service
            .start_turn(
                &sender,
                &json!({ "sessionId": session_id, "prompt": "Debug build warnings" }),
                None,
            )
            .await
            .unwrap();
        complete_turn(&adapter, "turn-1", "Removed unused imports across po-app.");
        settle().await;
        assert_eq!(calls.borrow().len(), 1);

        // Native runtime title arrives while fallback summarizer is still awaiting HTTP.
        adapter.emit(json!({
            "type": "session.updated",
            "providerSessionId": "thread-1",
            "payload": { "title": "Fix po-app build warnings" },
        }));
        let _ = release.send(Some("Stale Fallback Title".into()));
        settle().await;

        assert_eq!(
            current_title(&harness.service, &sender, &session_id),
            "Fix po-app build warnings"
        );
    });
}

#[test]
fn resumed_session_preserves_settled_title_against_placeholder_bootstrap_and_skips_resummarizing() {
    run(async {
        let (summarizer, calls) =
            ScriptedSummarizer::new(vec![Some("Unexpected Re-Summary".into())]);
        let harness = create_service_harness(HarnessOptions {
            title_summarizer: Some(summarizer),
            title_grace_override: Some(Duration::ZERO),
            default_provider_title: Some("Codex session".into()),
            ..Default::default()
        });
        harness.persistence.persisted.borrow_mut().push((
            "saved-session-1".into(),
            json!({
                "sessionId": "saved-session-1",
                "workspaceRoot": "/workspace",
                "runtimeId": "codex",
                "provider": "codex",
                "providerSessionId": "thread-1",
                "title": "Saved Auth Investigation",
                "titleSource": "auto",
                "createdAt": "2026-01-01T00:00:00Z",
                "updatedAt": "2026-01-01T00:00:10Z",
                "terminalState": "idle",
                "lastSequence": 0,
                "events": [],
            }),
        ));
        let (sender, _) = create_sender(5);
        let resumed = harness
            .service
            .resume_session(
                &sender,
                &json!({ "sessionId": "saved-session-1", "runtimeId": "codex" }),
                "/workspace",
            )
            .await
            .unwrap();
        assert_eq!(
            resumed["session"]["title"], "Saved Auth Investigation",
            "placeholder provider bootstrap title must never overwrite a settled saved title"
        );

        let adapter = harness.adapter(0);
        configure_sequential_turns(&adapter);
        harness
            .service
            .start_turn(
                &sender,
                &json!({ "sessionId": "saved-session-1", "prompt": "Follow up question" }),
                None,
            )
            .await
            .unwrap();
        complete_turn(&adapter, "turn-1", "Answered follow-up.");
        settle().await;

        assert_eq!(
            calls.borrow().len(),
            0,
            "already-settled saved session should not re-trigger auto summarization"
        );
        assert_eq!(
            current_title(&harness.service, &sender, "saved-session-1"),
            "Saved Auth Investigation"
        );
    });
}

#[test]
fn summarizer_returning_refusal_or_none_silently_keeps_clean_provisional_title() {
    run(async {
        let (summarizer, calls) = ScriptedSummarizer::new(vec![
            Some("I cannot generate a title for this.".into()),
            None,
        ]);
        let harness = create_service_harness(HarnessOptions {
            title_summarizer: Some(summarizer),
            title_grace_override: Some(Duration::ZERO),
            default_provider_title: Some("Codex session".into()),
            ..Default::default()
        });
        let (sender, _) = create_sender(6);
        let created = harness
            .service
            .create_session(&sender, &json!({ "runtimeId": "codex" }), "/workspace")
            .await
            .unwrap();
        let session_id = created["session"]["id"].as_str().unwrap().to_owned();
        let adapter = harness.adapter(0);
        configure_sequential_turns(&adapter);

        harness
            .service
            .start_turn(
                &sender,
                &json!({ "sessionId": session_id, "prompt": "修复主题切换闪烁问题。" }),
                None,
            )
            .await
            .unwrap();
        complete_turn(&adapter, "turn-1", "排查并修复了闪烁。");
        settle().await;

        assert_eq!(calls.borrow().len(), 1);
        assert_eq!(
            current_title(&harness.service, &sender, &session_id),
            "修复主题切换闪烁问题"
        );
        assert!(harness.logger.warnings.borrow().is_empty());
    });
}
