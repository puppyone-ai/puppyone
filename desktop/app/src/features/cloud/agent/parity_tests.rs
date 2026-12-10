//! End-to-end Cloud Hosted (`cloud-pi`) and cloud computer CLI parity tests
//! running strictly through [`UnifiedChatConversation`], [`UnifiedChatItem`],
//! [`CloudHostedSessionPort`], the computer's Host, and [`HostedChats`].
use super::HostedChats;
use super::picker::attach_cloud_picker;
use crate::agent::contract::session_port::{AgentSessionPort, InputPart, MachineCapabilities};
use crate::cloud::auth::Cancellation;
use crate::cloud::auth::model::ApiRequest;
use crate::features::agent_bench::{AgentBenchItem, RetainedItem};
use crate::features::chat_session::{
    AgentRouting, ChatPolicy, UnifiedChatConversation, UnifiedSessionController,
    UnifiedSessionState, agent_state, chat_view,
};
use crate::features::session_ports::{CloudAgentState, Hub};
use crate::features::session_ports::{
    CloudHostedSessionPort, error_diagnostic_lines, error_label_key,
};
use crate::wake::Wake;
use crate::workspace::cloud::agent::{Client, Error, Event, Session, Transport};
use gpui::{Entity, Image, ImageFormat, Modifiers, TestAppContext, VisualTestContext, px};
use serde_json::{Value, json};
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

fn settle(cx: &mut VisualTestContext, what: &str, ready: &dyn Fn(&mut VisualTestContext) -> bool) {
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
        attach_cloud_picker(&mut conv, hub.project().to_owned(), None, window, cx);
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
fn cloud_session_shares_chat_shell_geometry_and_capability_composer_slots(cx: &mut TestAppContext) {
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

/// A chat of the computer's own CLI runs its turn on the computer's Host,
/// never through the hosted Control Plane; reopened from its saved tab, it
/// restores the Host's record of the conversation.
#[gpui::test]
fn a_computer_cli_chat_runs_on_its_host_and_reopens_from_the_hosts_record(cx: &mut TestAppContext) {
    use crate::features::cloud::agent_compute::testing::{self, CloudHost};
    use crate::features::cloud::agent_compute::{global_computer_agents, retained_computer_chat};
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
                message: "a CLI chat never calls the hosted Control Plane".into(),
            })
        }
        fn events(&self, _: &str, _: u64, _: &Cancellation) -> Result<Vec<Event>, Error> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(Vec::new())
        }
    }

    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let computer = testing::computer(true, &["codex"]);
    let store = cx.update(global_computer_agents);
    cx.update(|cx| testing::install(&store, &computer, cx));
    let dir = tempfile::tempdir().unwrap();
    let transport = Arc::new(CountingTransport {
        calls: AtomicUsize::new(0),
    });
    let hub = Hub::new(
        Client::new_optional(transport.clone(), "proj-bondi".into(), None),
        "puppyone-cloud://api/u1/proj-bondi/root/".into(),
        dir.path().to_path_buf(),
        Box::new(|| {}),
    );
    let mut chats = HostedChats::default();
    chats.open_hub(hub);
    let cx = cx.add_empty_window();
    let root = std::path::Path::new("puppyone-cloud://proj-bondi");
    const PROMPT: &str = "你能操纵电脑吗?";

    let first = cx
        .update(|window, cx| {
            chats.computer_chat_for_project(
                "proj-bondi",
                root,
                None,
                "codex",
                Some(CloudHost::model("codex")),
                Some(PROMPT.into()),
                window,
                cx,
            )
        })
        .expect("a chat of Codex");
    let conversation = first.conversation().clone();
    settle(cx, "the Host answered", &|cx| {
        conversation.read_with(cx, |c, _| {
            c.controller().projection().messages.len() == 2
                && !c.controller().snapshot().running()
                && c.presentation().is_some_and(|p| p.session_id.is_some())
        })
    });
    conversation.read_with(cx, |c, _| {
        let projection = c.controller().projection();
        assert_eq!(projection.messages[0].text, PROMPT);
        assert_eq!(projection.messages[1].text, format!("codex ran {PROMPT}"));
    });
    assert_eq!(
        *computer.host.turns.lock().unwrap(),
        vec![("codex".to_owned(), PROMPT.to_owned())]
    );
    assert_eq!(transport.calls.load(Ordering::SeqCst), 0);

    let retained = cx.update(|_, cx| first.retained(cx));
    let RetainedItem::Chat {
        runtime_id,
        runtime,
        thread,
        ..
    } = retained.clone()
    else {
        panic!("a chat: {retained:?}");
    };
    let (agent, session) =
        retained_computer_chat(runtime_id.as_deref(), runtime.as_str(), thread.as_deref())
            .expect("a chat of the computer's CLI");
    assert_eq!(agent, "codex");
    let session = session.expect("the Host's session");

    let again = cx
        .update(|window, cx| {
            chats.computer_chat_for_project(
                "proj-bondi",
                root,
                Some(&session),
                &agent,
                None,
                None,
                window,
                cx,
            )
        })
        .expect("reopened");
    let conversation = again.conversation().clone();
    settle(cx, "the Host's record restored", &|cx| {
        conversation.read_with(cx, |c, _| c.controller().projection().messages.len() == 2)
    });
    conversation.read_with(cx, |c, _| {
        let presentation = c.presentation().expect("presentation");
        assert_eq!(presentation.session_id.as_deref(), Some(session.as_str()));
        assert_eq!(presentation.runtime_icon_key.as_deref(), Some("codex"));
    });
    assert_eq!(computer.host.turns.lock().unwrap().len(), 1);
    assert_eq!(transport.calls.load(Ordering::SeqCst), 0);
}
