use super::{AgentChats, OpenFailure};
use crate::agent::contract::session_port::AgentSessionPreparation;
use crate::features::session_ports::install_for_test;
use gpui::{AppContext as _, TestAppContext, VisualTestContext};
use po_agent::agent::application::agent_requests::AgentRequests;
use po_agent::agent::application::tests::harness::{HarnessOptions, create_service_harness};
use po_agent::agent::bootstrap::engine::{
    AgentEngineHandle, AgentEngineServices, window_root_authorizer,
};
use std::rc::Rc;

impl AgentChats {
    /// Exercise the real per-folder client against a controlled Channel 1 service.
    pub(crate) fn with_test_engine(service: std::sync::Arc<dyn super::Channel1Handler>) -> Self {
        Self {
            link: Some(super::WindowLink::InProcess(service)),
            ..Self::new(1)
        }
    }
}

fn start_server() -> AgentEngineHandle {
    AgentEngineHandle::start(Box::new(|roots| {
        let harness = create_service_harness(HarnessOptions::default());
        Ok(AgentEngineServices {
            requests: AgentRequests {
                agent_service: Rc::new(harness.service.clone()),
                local_agent_inventory: None,
                authorize_workspace_root: window_root_authorizer(roots),
                resolve_workspace_resource: None,
                attachment_store: None,
                pick_workspace_paths: None,
            },
            service: harness.service,
            attachment_store: None,
        })
    }))
    .expect("host")
}

/// Lets the engine thread answer until `done` holds.
fn settle(cx: &mut VisualTestContext, done: impl Fn(&mut VisualTestContext) -> bool) {
    for _ in 0..400 {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(done(cx), "never settled");
}

/// A new chat kept ready prepares its session before any prompt; the
/// first prompt goes to it; a chat for another folder replaces it.
#[gpui::test]
fn a_chat_prepared_ahead_takes_the_first_prompt(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let host = start_server();
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let one = crate::platform::paths::canonical_user_path(one.path()).unwrap();
    let two = crate::platform::paths::canonical_user_path(two.path()).unwrap();
    cx.update(|cx| install_for_test(host.clone(), cx));
    let chats = cx.new(|_| {
        let mut chats = AgentChats::new(9);
        chats.set_roots(vec![one.clone(), two.clone()]);
        chats
    });
    let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);
    let reserved = |cx: &mut VisualTestContext| {
        chats.read_with(cx, |c, _| c.reserve.as_ref().map(|r| r.panel.clone()))
    };
    cx.update(|window, cx| chats.update(cx, |c, cx| c.reserve(&one, "codex", window, cx)));
    let panel = reserved(cx).expect("a chat kept ready");
    settle(cx, |cx| {
        panel.read_with(cx, |p, _| p.agent_state().unwrap().session_preparation)
            == AgentSessionPreparation::Ready
    });

    // The same Agent and folder keep it; the first prompt goes to it.
    cx.update(|window, cx| chats.update(cx, |c, cx| c.reserve(&one, "codex", window, cx)));
    assert_eq!(reserved(cx).map(|p| p.entity_id()), Some(panel.entity_id()));
    cx.update(|window, cx| {
        chats.update(cx, |c, cx| {
            c.prepare_seeded(&one, "codex", "Hello", window, cx)
                .unwrap()
        })
    });
    assert!(reserved(cx).is_none(), "taken by the first prompt");
    settle(cx, |cx| {
        panel.read_with(cx, |p, _| {
            p.agent_state()
                .unwrap()
                .projection
                .messages
                .iter()
                .any(|m| m.text == "Hello")
        })
    });

    // Another folder replaces the chat kept ready.
    cx.update(|window, cx| chats.update(cx, |c, cx| c.reserve(&one, "codex", window, cx)));
    let first = reserved(cx).unwrap().entity_id();
    cx.update(|window, cx| chats.update(cx, |c, cx| c.reserve(&two, "codex", window, cx)));
    let second = reserved(cx).unwrap().entity_id();
    assert_ne!(first, second);
    cx.update(|_, cx| chats.update(cx, |c, _| c.shutdown()));
    drop(host);
}

/// Staging HTML File Mode context (`@rel_path`, PNG bytes, and prompt) onto
/// a local chat panel preserves both references and prompt text cleanly.
#[gpui::test]
fn html_file_mode_context_stages_workspace_file_png_and_prompt(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let host = start_server();
    let dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(dir.path()).unwrap();
    std::fs::write(root.join("index.html"), "<h1>Hello</h1>").unwrap();
    cx.update(|cx| install_for_test(host.clone(), cx));
    let chats = cx.new(|_| {
        let mut chats = AgentChats::new(10);
        chats.set_roots(vec![root.clone()]);
        chats
    });
    let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);
    let item = cx.update(|window, cx| {
        chats.update(cx, |c, cx| {
            c.prepare(&root, "codex", None, window, cx).unwrap()
        })
    });
    use crate::features::agent_bench::AgentBenchItem as _;
    let panel = item
        .view()
        .downcast::<crate::features::chat_session::UnifiedChatConversation>()
        .expect("unified local chat view");
    settle(cx, |cx| {
        panel.read_with(cx, |p, _| p.agent_state().unwrap().initialized)
    });

    let png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    cx.update(|window, cx| {
        panel.update(cx, |p, cx| {
            p.stage_html_context(
                "index.html",
                Some(("capture.png".into(), png)),
                "Fix the header spacing",
                window,
                cx,
            );
        });
    });
    settle(cx, |cx| {
        panel.read_with(cx, |p, _| {
            let (draft, _) = p.debug_staged_summary();
            draft.contains("Fix the header spacing")
        })
    });
    panel.read_with(cx, |p, _| {
        let (draft, refs) = p.debug_staged_summary();
        assert!(draft.contains("Fix the header spacing"), "draft={draft:?}");
        assert!(
            refs.iter().any(|r| r.contains("capture.png")),
            "refs={refs:?}"
        );
    });
    cx.update(|_, cx| chats.update(cx, |c, _| c.shutdown()));
    drop(host);
}

#[test]
fn open_failures_name_their_cause() {
    let key = |code: &str| {
        OpenFailure {
            code: Some(code.into()),
            retryable: false,
        }
        .message_key()
    };
    assert_eq!(
        key("RESUME_TIMED_OUT"),
        Some("agent.history.openError.timedOut")
    );
    assert_eq!(
        key("WORKSPACE_MISMATCH"),
        Some("agent.history.openError.workspaceMismatch")
    );
    assert_eq!(key("SOMETHING_ELSE"), None);
    assert_eq!(OpenFailure::default().message_key(), None);
    for code in [
        "SESSION_NOT_FOUND",
        "SOURCE_CHANGED",
        "HISTORY_READ_FAILED",
        "AUTH_REQUIRED",
        "AUTH_EXPIRED",
        "RUNTIME_UNAVAILABLE",
        "RESUME_UNSUPPORTED",
        "PROTOCOL_ERROR",
    ] {
        let message = key(code).unwrap();
        assert_ne!(crate::localization::t(message), message, "{code}");
    }
}
