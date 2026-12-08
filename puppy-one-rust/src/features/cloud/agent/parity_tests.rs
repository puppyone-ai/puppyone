//! End-to-end Cloud Hosted (`cloud-pi`) and Cloud Personal BYO parity tests
//! running strictly through [`UnifiedChatConversation`], [`UnifiedChatItem`],
//! [`CloudHostedSessionPort`], [`CloudByoSessionPort`], and [`HostedChats`].
use crate::features::session_ports::apply_byo_stream_update;
use crate::features::session_ports::ByoSessionRecord;
use crate::features::session_ports::{CloudAgentState, Hub};
use super::picker::attach_cloud_picker;
use crate::features::session_ports::{
    CloudHostedSessionPort, error_diagnostic_lines, error_label_key,
};
use super::HostedChats;
use crate::features::session_ports::HostedHistory;
use crate::agent::connections::legacy_runtime_registry::Runtime;
use crate::agent::contract::session_port::{AgentSessionPort, InputPart, MachineCapabilities};
use crate::agent::host::remote_byo::RemoteByoUpdate;
use crate::cloud::auth::Cancellation;
use crate::cloud::auth::model::ApiRequest;
use crate::features::agent_bench::{AgentBenchItem, RetainedItem};
use crate::features::chat_session::{
    AgentRouting, ChatPolicy, UnifiedChatConversation, UnifiedSessionController,
    UnifiedSessionState, agent_state, chat_view,
};
use crate::features::chat_session::ConversationHistorySource;
use crate::wake::Wake;
use crate::workspace::cloud::agent::{Client, Error, Event, Run, RunSnapshot, Session, Transport};
use crate::workspace::cloud::personal_agent::{CliAgentId, ReasoningEffort};
use gpui::{Entity, Image, ImageFormat, Modifiers, TestAppContext, VisualTestContext, px};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[test]
fn error_label_only_reports_busy_for_agent_session_busy() {
    assert_eq!(
        error_label_key(Some(409), Some("agent_session_busy")),
        "cloud.agent.busy"
    );
    assert_eq!(
        error_label_key(Some(409), Some("agent_model_unconfigured")),
        "native.cloudAgent.modelUnconfigured"
    );
    assert_eq!(
        error_label_key(Some(409), Some("project_agent_not_ready")),
        "native.cloudAgent.projectNotReady"
    );
    assert_eq!(
        error_label_key(Some(409), Some("agent_unavailable")),
        "native.cloudAgent.unavailable"
    );
    assert_eq!(
        error_label_key(Some(409), Some("workbench_not_running")),
        "native.cloudAgent.workspaceChanged"
    );
    assert_eq!(
        error_label_key(Some(503), Some("managed_agent_inference_disabled")),
        "native.cloudAgent.serviceUnavailable"
    );
    // An unknown HTTP 409 must never falsely claim an active task.
    assert_eq!(
        error_label_key(Some(409), None),
        "native.cloudAgent.conflict"
    );
    assert_eq!(
        error_label_key(Some(409), Some("unknown_conflict")),
        "native.cloudAgent.conflict"
    );
}

#[test]
fn diagnostics_surface_status_code_and_request_id() {
    let state = CloudAgentState {
        error_status: Some(409),
        error_code: Some("agent_model_unconfigured"),
        error_request_id: Some("req-xyz".into()),
        ..Default::default()
    };
    assert_eq!(
        error_diagnostic_lines(&state, "The service rejected this request.".into()),
        vec![
            "HTTP 409 · agent_model_unconfigured".to_owned(),
            "Request ID: req-xyz".to_owned(),
            "The service rejected this request.".to_owned(),
        ]
    );
}

/// A Cloud whose run waits for approval of one `bash` call.
#[derive(Default)]
struct Waiting {
    /// The approval requests received: path and body.
    approvals: Mutex<Vec<(String, Value)>>,
    /// Refuse approvals with HTTP 403.
    refuse: AtomicBool,
    decided: AtomicBool,
}
impl Waiting {
    fn run(&self, request: &str) -> Value {
        let decided = self.decided.load(Ordering::SeqCst);
        json!({"id": "run-1", "project_id": "project-a", "workbench_id": "wb-1",
            "agent_id": "agent-1", "session_id": "session-1", "request_id": request,
            "prompt": "Clean the build folder",
            "state": if decided { "running" } else { "waiting_approval" },
            "sequence": if decided { 4 } else { 2 }, "snapshot": {"text": "Working"},
            "tools": [{"call_id": "call-1", "name": "bash",
                "input": {"command": "rm -r build"},
                "state": if decided { "approved" } else { "waiting" }}],
            "created_at": "2026-11-01T00:00:00Z", "updated_at": "2026-11-01T00:00:00Z"})
    }
}
impl Transport for Waiting {
    fn request(&self, request: ApiRequest) -> Result<Value, Error> {
        if request.path.contains("/approvals/") {
            self.approvals.lock().unwrap().push((
                request.path.clone(),
                request.body.clone().unwrap_or_default(),
            ));
            if self.refuse.load(Ordering::SeqCst) {
                return Err(Error {
                    status: Some(403),
                    code: None,
                    request_id: Some("req-403".into()),
                    unknown: false,
                    message: "Only the person who asked can approve.".into(),
                });
            }
            self.decided.store(true, Ordering::SeqCst);
        }
        let id = request
            .body
            .as_ref()
            .and_then(|b| b["request_id"].as_str().map(str::to_owned))
            .unwrap_or_else(|| "req".into());
        Ok(self.run(&id))
    }
    fn events(&self, _: &str, _: u64, _: &Cancellation) -> Result<Vec<Event>, Error> {
        std::thread::sleep(std::time::Duration::from_millis(20));
        Ok(vec![])
    }
}

type Fixture<'a> = (
    Entity<UnifiedChatConversation>,
    Arc<CloudHostedSessionPort>,
    Arc<Waiting>,
    tempfile::TempDir,
    &'a mut VisualTestContext,
);

fn settle(
    cx: &mut VisualTestContext,
    what: &str,
    ready: &dyn Fn(&mut VisualTestContext) -> bool,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !ready(cx) {
        cx.run_until_parked();
        assert!(
            std::time::Instant::now() < deadline,
            "{what} did not settle"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn spawn_hosted_view<'a>(
    cx: &'a mut TestAppContext,
    hub: Arc<Hub>,
    key: &str,
    session: Option<Session>,
    shared: bool,
) -> (
    Entity<UnifiedChatConversation>,
    Arc<CloudHostedSessionPort>,
    &'a mut VisualTestContext,
) {
    let initial_sid = session.as_ref().map(|s| s.id.clone());
    let current_user = hub.current_user().map(str::to_owned);
    let port = Arc::new(CloudHostedSessionPort::new(hub.clone(), key, session, shared).unwrap());
    let (wake, changes) = Wake::channel();
    let port_dyn: Arc<dyn AgentSessionPort> = port.clone();
    let controller = UnifiedSessionController::new(port_dyn, initial_sid, current_user, wake);
    let (conversation, cx) = cx.add_window_view(|window, cx| {
        let mut conv = UnifiedChatConversation::new(controller, changes, None, window, cx);
        attach_cloud_picker(&mut conv, hub, None, window, cx);
        conv
    });
    (conversation, port, cx)
}

/// A hosted conversation whose submitted prompt is waiting for approval.
fn waiting(cx: &mut TestAppContext, refuse: bool) -> Fixture<'_> {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let cloud = Arc::new(Waiting::default());
    cloud.refuse.store(refuse, Ordering::SeqCst);
    let dir = tempfile::tempdir().unwrap();
    let hub = Hub::new(
        Client::new(cloud.clone(), "project-a".into(), "wb-1".into()),
        "puppyone-cloud://test/approvals".into(),
        dir.path().to_path_buf(),
        Box::new(|| {}),
    );
    let (conversation, port, cx) = spawn_hosted_view(cx, hub, "tab:0", None, false);
    conversation.update(cx, |c, _| {
        c.controller()
            .submit(vec![InputPart::Text {
                text: "Clean the build folder".into(),
            }])
            .unwrap();
    });
    let watched = conversation.clone();
    settle(cx, "the approval", &move |cx| {
        let approvals = watched.read_with(cx, |c, _| c.controller().projection().approvals.len());
        if approvals == 0 {
            return false;
        }
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.debug_bounds("agent-approval:accept").is_some()
            && cx.debug_bounds("agent-approval:decline").is_some()
    });
    (conversation, port, cloud, dir, cx)
}

fn press(cx: &mut VisualTestContext, decision: &'static str) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let at = cx
        .debug_bounds(decision)
        .unwrap_or_else(|| panic!("{decision} is offered"))
        .center();
    cx.simulate_click(at, Modifiers::default());
}

#[gpui::test]
fn a_waiting_run_shows_its_call_and_allow_sends_the_decision(cx: &mut TestAppContext) {
    let (conversation, port, cloud, _dir, cx) = waiting(cx, false);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("agent-approval-title:bash").is_some());
    assert!(cx.debug_bounds("agent-approval:decline").is_some());
    assert!(cx.debug_bounds("agent-approval:accept").is_some());
    assert!(
        cx.debug_bounds("agent-approval-status:Needs your approval")
            .is_some()
    );
    assert!(
        cloud.approvals.lock().unwrap().is_empty(),
        "nothing before the click"
    );
    press(cx, "agent-approval:accept");
    settle(cx, "the decision", &|_| {
        !cloud.approvals.lock().unwrap().is_empty()
    });
    let sent = cloud.approvals.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, "/agents/runs/run-1/approvals/call-1");
    assert_eq!(sent[0].1["allow"], true);
    assert!(
        sent[0].1["decision_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
    );
    settle(cx, "the dock leaving", &|cx| {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.debug_bounds("agent-approval:accept").is_none()
    });
    assert_eq!(cloud.approvals.lock().unwrap().len(), 1);
    assert_eq!(port.hosted_state_for_test().error, None);
    assert!(conversation.read_with(cx, |c, _| c.controller().snapshot().diagnostic.is_none()));
}

#[gpui::test]
fn deny_sends_the_refusal_for_the_waiting_call(cx: &mut TestAppContext) {
    let (_conversation, _port, cloud, _dir, cx) = waiting(cx, false);
    press(cx, "agent-approval:decline");
    settle(cx, "the decision", &|_| {
        !cloud.approvals.lock().unwrap().is_empty()
    });
    let sent = cloud.approvals.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, "/agents/runs/run-1/approvals/call-1");
    assert_eq!(sent[0].1["allow"], false);
}

#[gpui::test]
fn a_refused_decision_is_reported_and_the_call_keeps_waiting(cx: &mut TestAppContext) {
    let (conversation, port, cloud, _dir, cx) = waiting(cx, true);
    press(cx, "agent-approval:accept");
    settle(cx, "the refusal", &|_| {
        let state = port.hosted_state_for_test();
        state.error_status == Some(403) && state.resolving.is_none()
    });
    let state = port.hosted_state_for_test();
    assert_eq!(state.error_request_id.as_deref(), Some("req-403"));
    assert_eq!(cloud.approvals.lock().unwrap().len(), 1);
    assert_eq!(
        conversation.read_with(cx, |c, _| c.controller().projection().approvals.len()),
        1,
        "the call is still waiting"
    );
    assert_eq!(
        error_label_key(state.error_status, state.error_code),
        "cloud.agent.permissionDenied"
    );
    assert!(cx.debug_bounds("agent-approval:accept").is_some());
    // Trying again sends the same decision again (idempotency via CloudAgentController).
    press(cx, "agent-approval:accept");
    settle(cx, "the retry", &|_| {
        cloud.approvals.lock().unwrap().len() == 2
    });
    let sent = cloud.approvals.lock().unwrap().clone();
    assert_eq!(sent[0].1["decision_id"], sent[1].1["decision_id"]);
}

#[gpui::test]
fn empty_hosted_chat_toggles_between_private_and_team_channel(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let dir = tempfile::tempdir().unwrap();
    let cloud = Arc::new(Waiting::default());
    let hub = Hub::new_with_user(
        Client::new(cloud, "project-a".into(), "wb-1".into()),
        "puppyone-cloud://api/user-bob/project-a/root/".into(),
        dir.path().to_path_buf(),
        Some("user-bob".into()),
        Box::new(|| {}),
    );
    hub.set_team_machine(true);
    let (_conversation, port, cx) = spawn_hosted_view(cx, hub, "empty-tab", None, true);
    settle(cx, "empty hosted chat ready", &|cx| {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.debug_bounds("hosted-channel-private").is_some()
            && cx.debug_bounds("hosted-channel-team").is_some()
    });
    assert!(port.hosted_state_for_test().is_shared());

    press(cx, "hosted-channel-private");
    settle(cx, "private toggled on", &|_| {
        !port.hosted_state_for_test().is_shared()
    });
    press(cx, "hosted-channel-team");
    settle(cx, "team visible toggled back on", &|_| {
        port.hosted_state_for_test().is_shared()
    });
}

#[gpui::test]
fn personal_cloud_empty_chat_hides_visibility_toggle(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let dir = tempfile::tempdir().unwrap();
    let cloud = Arc::new(Waiting::default());
    let hub = Hub::new_with_user(
        Client::new(cloud, "project-personal".into(), "wb-1".into()),
        "puppyone-cloud://api/user-bob/project-personal/root/".into(),
        dir.path().to_path_buf(),
        Some("user-bob".into()),
        Box::new(|| {}),
    );
    let (_conversation, _port, cx) = spawn_hosted_view(cx, hub, "personal-tab", None, false);
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("hosted-channel-team").is_none());
    assert!(cx.debug_bounds("hosted-channel-private").is_none());
}

#[derive(Default)]
struct TeammateTaskCloud {
    takeover_calls: Mutex<Vec<String>>,
    taken_over: AtomicBool,
}
impl Transport for TeammateTaskCloud {
    fn request(&self, request: ApiRequest) -> Result<Value, Error> {
        if request.path.ends_with("/takeover") {
            self.takeover_calls.lock().unwrap().push(request.path);
            self.taken_over.store(true, Ordering::SeqCst);
            return Ok(json!({
                "id": "session-team-1",
                "agent_id": "agent-1",
                "title": "Q2 report",
                "mode": "cloud_pi",
                "visibility": "project",
                "owner_user_id": "user-bob",
                "owner_name": "Bob",
                "updated_at": "2026-12-04T01:05:00Z"
            }));
        }
        if request.path.ends_with("/runs") {
            let owner_id = if self.taken_over.load(Ordering::SeqCst) {
                "user-bob"
            } else {
                "user-alice"
            };
            let owner_name = if self.taken_over.load(Ordering::SeqCst) {
                "Bob"
            } else {
                "Alice"
            };
            return Ok(json!({
                "data": [{
                    "id": "run-1",
                    "project_id": "project-team",
                    "workbench_id": "wb-1",
                    "agent_id": "agent-1",
                    "session_id": "session-team-1",
                    "request_id": "req-1",
                    "user_id": "user-alice",
                    "sender_name": "Alice",
                    "session_visibility": "project",
                    "session_owner_user_id": owner_id,
                    "session_owner_name": owner_name,
                    "prompt": "Draft the Q2 report",
                    "state": "completed",
                    "sequence": 2,
                    "snapshot": {"text": "Here is the Q2 summary."},
                    "tools": [],
                    "created_at": "2026-12-04T01:00:00Z",
                    "updated_at": "2026-12-04T01:01:00Z"
                }]
            }));
        }
        Ok(json!({}))
    }
    fn events(&self, _: &str, _: u64, _: &Cancellation) -> Result<Vec<Event>, Error> {
        std::thread::sleep(std::time::Duration::from_millis(20));
        Ok(vec![])
    }
}

#[gpui::test]
fn teammate_task_shows_readonly_dock_and_takeover_unlocks_composer(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let dir = tempfile::tempdir().unwrap();
    let cloud = Arc::new(TeammateTaskCloud::default());
    let hub = Hub::new_with_user(
        Client::new(cloud.clone(), "project-team".into(), "wb-1".into()),
        "puppyone-cloud://api/user-bob/project-team/root/".into(),
        dir.path().to_path_buf(),
        Some("user-bob".into()),
        Box::new(|| {}),
    );
    hub.set_team_machine(true);
    let session = Session {
        id: "session-team-1".into(),
        agent_id: "agent-1".into(),
        title: Some("Q2 report".into()),
        mode: "cloud_pi".into(),
        visibility: Some("project".into()),
        owner_user_id: Some("user-alice".into()),
        owner_name: Some("Alice".into()),
        updated_at: "2026-12-04T01:01:00Z".into(),
    };
    let (conversation, _port, cx) = spawn_hosted_view(cx, hub, "team-tab", Some(session), true);
    settle(cx, "teammate read-only dock ready", &|cx| {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.debug_bounds("hosted-readonly-dock").is_some()
            && cx.debug_bounds("hosted-task-owner").is_some()
            && cx.debug_bounds("hosted-task-fork").is_some()
            && cx.debug_bounds("hosted-task-takeover").is_some()
    });
    assert!(conversation.read_with(cx, |c, _| c.controller().snapshot().is_teammate_readonly()));

    press(cx, "hosted-task-takeover");
    settle(cx, "takeover unlocks composer", &|cx| {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        !conversation.read_with(cx, |c, _| c.controller().snapshot().is_teammate_readonly())
            && cx.debug_bounds("hosted-readonly-dock").is_none()
            && cx.debug_bounds("hosted-task-handoff-notice").is_some()
    });
    assert_eq!(
        cloud.takeover_calls.lock().unwrap().as_slice(),
        &["/agents/sessions/session-team-1/takeover"]
    );
}

#[gpui::test]
fn cloud_session_shares_chat_shell_geometry_and_capability_composer_slots(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    crate::localization::set_current("en");
    let dir = tempfile::tempdir().unwrap();
    let cloud = Arc::new(Waiting::default());
    let hub = Hub::new_with_user(
        Client::new(cloud, "project-team".into(), "wb-1".into()),
        "puppyone-cloud://api/user-bob/project-team/root/".into(),
        dir.path().to_path_buf(),
        Some("user-bob".into()),
        Box::new(|| {}),
    );
    hub.set_team_machine(true);
    let (_conversation, _port, cx) = spawn_hosted_view(cx, hub, "parity-tab", None, true);
    cx.simulate_resize(gpui::size(px(640.), px(720.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    let panel = cx
        .debug_bounds("agent-chat-panel")
        .expect("Cloud renders inside shared ChatSessionShell");
    let dock = cx
        .debug_bounds("agent-dock")
        .expect("Cloud renders inside shared ChatSessionShell dock");
    let composer = cx
        .debug_bounds("agent-composer-input")
        .expect("Cloud renders shared ComposerView");
    assert!(
        f32::from(composer.origin.x - dock.origin.x)
            >= crate::features::chat_session::CHAT_GUTTER - 1.,
        "Cloud composer must use shared CHAT_GUTTER ({}px), got composer={composer:?} dock={dock:?}",
        crate::features::chat_session::CHAT_GUTTER
    );
    assert!(
        f32::from(panel.bottom() - composer.bottom())
            >= crate::features::chat_session::DOCK_BOTTOM_PADDING,
        "Cloud composer must use shared DOCK_BOTTOM_PADDING ({}px), got panel={panel:?} composer={composer:?}",
        crate::features::chat_session::DOCK_BOTTOM_PADDING
    );
    assert!(
        cx.debug_bounds("cloud-chat-agent-picker:Puppyone Agent")
            .is_some(),
        "Cloud composer renders interactive Cloud Agent picker beside Send"
    );
    assert!(
        cx.debug_bounds("hosted-channel-team").is_some()
            && cx.debug_bounds("hosted-channel-private").is_some(),
        "Empty Team Cloud draft renders VisibilityToggle inside composer toolbar"
    );
}

#[gpui::test]
fn cloud_conversation_stages_pasted_png_images_and_enforces_limit(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let dir = tempfile::tempdir().unwrap();
    let cloud = Arc::new(Waiting::default());
    let hub = Hub::new_with_user(
        Client::new(cloud, "project-img".into(), "wb-1".into()),
        "puppyone-cloud://api/user-bob/project-img/root/".into(),
        dir.path().to_path_buf(),
        Some("user-bob".into()),
        Box::new(|| {}),
    );
    let (conversation, _port, cx) = spawn_hosted_view(cx, hub, "img-tab", None, false);
    cx.run_until_parked();

    let mut png = Vec::new();
    image::RgbaImage::from_pixel(2, 2, image::Rgba([0x10, 0x80, 0xF0, 0xFF]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("encode png");

    // Paste 5 images -> first 4 stage cleanly, 5th surfaces limit notice.
    let pasted = crate::ui::form_input::PastedFiles {
        images: (0..5)
            .map(|_| Image::from_bytes(ImageFormat::Png, png.clone()))
            .collect(),
        paths: Vec::new(),
    };
    conversation.update_in(cx, |s, window, cx| {
        s.stage_pasted_files(&pasted, window, cx);
        assert_eq!(s.staged_image_count(), 4);
        assert!(s.drop_notice().is_some());
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("agent-attachment:pasted-image-1.png:ready")
            .is_some(),
        "staged Cloud image renders on shared 40px visual attachment shelf"
    );
}

#[test]
fn apply_byo_stream_update_streams_deltas_tool_cards_and_terminal_states() {
    let mut run = Run {
        id: "byo-1".into(),
        project_id: "proj-1".into(),
        workbench_id: None,
        agent_id: "codex".into(),
        session_id: "sess-1".into(),
        user_id: Some("user-1".into()),
        sender_name: None,
        sender_avatar_url: None,
        session_visibility: None,
        session_owner_user_id: None,
        session_owner_name: None,
        request_id: "byo-1".into(),
        prompt: "Inspect repo".into(),
        state: "running".into(),
        sequence: 1,
        stop_requested: false,
        snapshot: RunSnapshot {
            text: Some(String::new()),
            code: None,
        },
        publication: None,
        tools: Some(Vec::new()),
        created_at: String::new(),
        updated_at: String::new(),
    };
    let mut byo_error = None;

    let sid = apply_byo_stream_update(
        &mut run,
        &mut byo_error,
        RemoteByoUpdate::SessionReady {
            provider_session_id: "thr-123".into(),
        },
    );
    assert_eq!(sid.as_deref(), Some("thr-123"));

    apply_byo_stream_update(
        &mut run,
        &mut byo_error,
        RemoteByoUpdate::ToolStarted {
            call_id: "c1".into(),
            name: "command".into(),
            input: json!({"command": "ls"}),
        },
    );
    assert_eq!(run.tools.as_ref().unwrap().len(), 1);
    assert_eq!(run.tools.as_ref().unwrap()[0].state, "executing");

    apply_byo_stream_update(
        &mut run,
        &mut byo_error,
        RemoteByoUpdate::ToolCompleted {
            call_id: "c1".into(),
            name: "command".into(),
            output: Some("README.md".into()),
            is_error: false,
        },
    );
    assert_eq!(run.tools.as_ref().unwrap()[0].state, "completed");
    assert!(run.tools.as_ref().unwrap()[0].result.is_some());

    apply_byo_stream_update(
        &mut run,
        &mut byo_error,
        RemoteByoUpdate::AssistantDelta("Found ".into()),
    );
    apply_byo_stream_update(
        &mut run,
        &mut byo_error,
        RemoteByoUpdate::AssistantDelta("README.md".into()),
    );
    assert_eq!(run.snapshot.text.as_deref(), Some("Found README.md"));

    let final_sid = apply_byo_stream_update(
        &mut run,
        &mut byo_error,
        RemoteByoUpdate::Completed {
            text: "Found README.md".into(),
            provider_session_id: Some("thr-123".into()),
        },
    );
    assert_eq!(final_sid.as_deref(), Some("thr-123"));
    assert_eq!(run.state, "succeeded");
    assert!(byo_error.is_none());
}

#[test]
fn hosted_view_delays_loading_flash_and_keeps_composer_interactive_while_fetching_runs() {
    let mut snapshot = UnifiedSessionState {
        capabilities: MachineCapabilities::cloud_hosted(),
        loading: true,
        runs_empty: true,
        ..UnifiedSessionState::default()
    };
    let state = agent_state(&snapshot, Default::default);
    let routing = AgentRouting::default();
    let policy = ChatPolicy {
        hidden_runtime_ids: &[],
        presented: true,
        pending_connection_model: None,
        compute: None,
        payments: false,
        compute_access_prompt: false,
        routing: &routing,
        runtime_locked: false,
    };

    // Before 150ms reveal threshold: zero loading flash, zero false empty-state, composer enabled!
    let early = chat_view(&snapshot, &state, &policy, false);
    assert!(!early.startup_loading);
    assert!(!early.show_ready_empty_state);
    assert!(!early.composer_disabled);

    // After 150ms reveal threshold: quiet loading shows, composer still allows drafting!
    let revealed = chat_view(&snapshot, &state, &policy, true);
    assert!(revealed.startup_loading);
    assert!(!revealed.show_ready_empty_state);
    assert!(!revealed.composer_disabled);

    // Once actively submitting, composer disables until accepted.
    snapshot.loading = false;
    snapshot.submitting = true;
    let submitting_view = chat_view(&snapshot, &state, &policy, false);
    assert!(submitting_view.composer_disabled);
}

#[gpui::test]
fn personal_byo_reopen_restores_transcript_runtime_icon_and_resume_id_without_hosted_calls(
    cx: &mut TestAppContext,
) {
    struct CountingTransport {
        calls: AtomicUsize,
    }
    impl Transport for CountingTransport {
        fn request(&self, _request: ApiRequest) -> Result<Value, Error> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Err(Error {
                status: Some(404),
                code: Some("not_found"),
                request_id: None,
                unknown: false,
                message: "Hosted Control Plane must not be called for Personal BYO sessions".into(),
            })
        }
        fn events(&self, _: &str, _: u64, _: &Cancellation) -> Result<Vec<Event>, Error> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(Vec::new())
        }
    }

    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let dir = tempfile::tempdir().unwrap();
    let storage = "puppyone-cloud://api/u1/proj-bondi/root/";
    let transport = Arc::new(CountingTransport {
        calls: AtomicUsize::new(0),
    });
    let hub = Hub::new(
        Client::new_optional(transport.clone(), "proj-bondi".into(), None),
        storage.into(),
        dir.path().to_path_buf(),
        Box::new(|| {}),
    );

    let mut provider_sessions = HashMap::new();
    provider_sessions.insert(CliAgentId::Codex, "codex-thread-999".to_owned());
    let record = ByoSessionRecord {
        version: 1,
        session_id: "byo-session-restart-1".into(),
        project_id: "proj-bondi".into(),
        cli: CliAgentId::Codex,
        runtime_id: "cloud-byo-codex".into(),
        model: Some("gpt-5.4".into()),
        reasoning_effort: Some(ReasoningEffort::High),
        title: "你能操纵电脑吗?".into(),
        created_at: "2026-12-07T01:00:00Z".into(),
        updated_at: "2026-12-07T01:00:10Z".into(),
        updated_at_ms: 1_765_000_010_000,
        next_seq: 2,
        provider_sessions,
        runs: vec![Run {
            id: "byo-run-1".into(),
            project_id: "proj-bondi".into(),
            workbench_id: None,
            agent_id: "codex".into(),
            session_id: "byo-session-restart-1".into(),
            user_id: Some("u1".into()),
            sender_name: None,
            sender_avatar_url: None,
            session_visibility: None,
            session_owner_user_id: None,
            session_owner_name: None,
            request_id: "byo-run-1".into(),
            prompt: "你能操纵电脑吗?".into(),
            state: "succeeded".into(),
            sequence: 1,
            stop_requested: false,
            snapshot: RunSnapshot {
                text: Some("我可以执行终端命令。".into()),
                code: None,
            },
            publication: None,
            tools: Some(Vec::new()),
            created_at: "2026-12-07T01:00:00Z".into(),
            updated_at: "2026-12-07T01:00:10Z".into(),
        }],
    };
    crate::features::session_ports::save_byo_session(dir.path(), storage, &record);
    crate::features::session_ports::clear_byo_memory();

    let history_snap = HostedHistory(hub.clone()).snapshot();
    assert_eq!(history_snap.sessions.len(), 1);
    assert_eq!(history_snap.sessions[0].id, "byo-session-restart-1");
    assert_eq!(
        history_snap.sessions[0].runtime_id.as_deref(),
        Some("cloud-byo-codex")
    );
    assert_eq!(
        history_snap.sessions[0]
            .runtime
            .as_ref()
            .and_then(|r| r.icon_key.as_deref()),
        Some("codex")
    );

    let mut chats = HostedChats::default();
    chats.open_hub(hub);
    let cx = cx.add_empty_window();
    let wrapper = cx.update(|window, cx| {
        chats
            .personal_byo_chat_for_project(
                "proj-bondi",
                std::path::Path::new("puppyone-cloud://proj-bondi"),
                Some("byo-session-restart-1"),
                Some(CliAgentId::Codex),
                Some("你能操纵电脑吗?"),
                None,
                None,
                None,
                false,
                window,
                cx,
            )
            .expect("restores BYO session at 0ms")
    });
    let item = wrapper.conversation().clone();
    cx.run_until_parked();

    // Zero Hosted Control Plane requests fired during cold reopen.
    assert_eq!(transport.calls.load(Ordering::SeqCst), 0);

    let retained = cx.update(|_, cx| wrapper.retained(cx));
    assert_eq!(
        retained,
        RetainedItem::Chat {
            runtime_id: Some("cloud-byo-codex".into()),
            runtime: Runtime::Codex,
            thread: Some("byo-session-restart-1".into()),
            title: "你能操纵电脑吗?".into(),
        }
    );

    item.read_with(cx, |conv, _| {
        let snap = conv.controller().snapshot();
        assert!(!snap.running());
        assert!(!snap.is_empty_conversation());
        assert_eq!(snap.selected_provider_id.as_deref(), Some("cloud-byo-codex"));
        let proj = conv.controller().projection();
        assert_eq!(proj.messages.len(), 2);
        assert_eq!(proj.messages[0].text, "你能操纵电脑吗?");
        assert_eq!(proj.messages[1].text, "我可以执行终端命令。");
        let pres = conv.presentation().expect("presentation");
        assert_eq!(pres.session_id.as_deref(), Some("byo-session-restart-1"));
        assert_eq!(pres.runtime_icon_key.as_deref(), Some("codex"));
        assert_eq!(pres.runtime_label.as_deref(), Some("Codex"));
        assert!(!pres.running);
    });

    // Changing model/effort inside the pinned conversation persists to disk.
    item.update(cx, |conv, _| {
        conv.controller()
            .set_controls(Some("o3".into()), Some("medium".into()), None);
    });
    settle(cx, "BYO controls persisted", &|_| {
        crate::features::session_ports::clear_byo_memory();
        crate::features::session_ports::load_byo_session(dir.path(), storage, "byo-session-restart-1")
            .is_some_and(|r| r.model.as_deref() == Some("o3"))
    });
    crate::features::session_ports::clear_byo_memory();
    let reloaded = crate::features::session_ports::load_byo_session(dir.path(), storage, "byo-session-restart-1")
        .expect("updated record persisted");
    assert_eq!(reloaded.model.as_deref(), Some("o3"));
    assert_eq!(reloaded.reasoning_effort, Some(ReasoningEffort::Medium));
    assert_eq!(
        reloaded
            .provider_sessions
            .get(&CliAgentId::Codex)
            .map(String::as_str),
        Some("codex-thread-999")
    );
}
