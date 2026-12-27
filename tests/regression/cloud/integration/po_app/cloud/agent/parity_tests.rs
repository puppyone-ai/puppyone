//! End-to-end Cloud Computer (built-in PuppyOne Agent and pinned CLI) parity
//! tests running strictly through [`UnifiedChatConversation`],
//! [`UnifiedChatItem`], [`CloudComputerSessionPort`], the computer's Server, and
//! [`CloudComputerChats`].
use super::CloudComputerChats;
use crate::agent::contract::session_port::MachineCapabilities;
use crate::features::agent_bench::{AgentBenchItem, RetainedItem};
use crate::features::chat_session::{
    AgentRouting, ChatPolicy, UnifiedSessionState, agent_state, chat_view,
};
use crate::features::cloud::agent_compute::testing::{self, TestCloudServer};
use crate::features::cloud::agent_compute::{
    built_in_agent, global_computer_agents, retained_computer_chat,
};
use crate::ui::form_input::PastedFiles;
use gpui::{Image, ImageFormat, TestAppContext, VisualTestContext};

fn settle(cx: &mut VisualTestContext, what: &str, ready: &dyn Fn(&mut VisualTestContext) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !ready(cx) {
        cx.run_until_parked();
        assert!(
            std::time::Instant::now() < deadline,
            "{what} did not settle"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn cloud_view_delays_loading_flash_and_keeps_composer_interactive_while_fetching_runs() {
    let mut snapshot = UnifiedSessionState {
        capabilities: MachineCapabilities::cloud_computer(Vec::new()),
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

#[gpui::test]
fn cloud_conversation_stages_up_to_four_pasted_images_on_shared_shelf(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let computer = testing::computer(true, &[]);
    let store = cx.update(global_computer_agents);
    cx.update(|cx| testing::install(&store, &computer, cx));
    let mut chats = CloudComputerChats::default();
    chats.register_test_project("proj-images");
    let root = std::path::Path::new("puppyone-cloud://proj-images");

    struct HostView(gpui::Entity<crate::features::chat_session::UnifiedChatConversation>);
    impl gpui::Render for HostView {
        fn render(
            &mut self,
            _window: &mut gpui::Window,
            _cx: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            self.0.clone()
        }
    }

    let (host_view, cx) = cx.add_window_view(|window, cx| {
        let item = chats
            .computer_chat_for_project(
                "proj-images",
                root,
                None,
                &built_in_agent(),
                None,
                None,
                None,
                Vec::new(),
                false,
                window,
                cx,
            )
            .expect("a cloud built-in chat");
        HostView(item.conversation().clone())
    });
    let conversation = host_view.read_with(cx, |h, _| h.0.clone());
    let png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3];
    let pasted = PastedFiles {
        images: (0..5)
            .map(|_| Image::from_bytes(ImageFormat::Png, png.clone()))
            .collect(),
        paths: vec![],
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

/// The built-in PuppyOne Agent runs its turn directly on the cloud computer's
/// Server through `CloudComputerSessionPort` (no legacy Control Plane calls, no
/// CLI sign-in) and reopens cleanly from the Server's record.
#[gpui::test]
fn built_in_cloud_chat_runs_on_server_and_reopens_from_server_record(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let computer = testing::computer(true, &[]);
    let store = cx.update(global_computer_agents);
    cx.update(|cx| testing::install(&store, &computer, cx));
    let mut chats = CloudComputerChats::default();
    chats.register_test_project("proj-builtin");
    let cx = cx.add_empty_window();
    let root = std::path::Path::new("puppyone-cloud://proj-builtin");
    let built_in = built_in_agent();
    const PROMPT: &str = "Summarize the workspace";

    let first = cx
        .update(|window, cx| {
            chats.computer_chat_for_project(
                "proj-builtin",
                root,
                None,
                &built_in,
                None,
                None,
                Some(PROMPT.into()),
                Vec::new(),
                false,
                window,
                cx,
            )
        })
        .expect("a built-in Agent chat");
    let conversation = first.conversation().clone();
    settle(cx, "the Server answered built-in turn", &|cx| {
        conversation.read_with(cx, |c, _| {
            c.controller().projection().messages.len() == 2
                && !c.controller().snapshot().running()
                && c.presentation().is_some_and(|p| p.session_id.is_some())
        })
    });
    conversation.read_with(cx, |c, _| {
        let projection = c.controller().projection();
        assert_eq!(projection.messages[0].text, PROMPT);
        assert_eq!(
            projection.messages[1].text,
            format!("{built_in} ran {PROMPT}")
        );
    });
    assert_eq!(
        *computer.host.turns.lock().unwrap(),
        vec![(built_in.clone(), PROMPT.to_owned())]
    );

    let retained = cx.update(|_, cx| first.retained(cx));
    let RetainedItem::Chat {
        runtime_id,
        runtime,
        thread,
        ..
    } = retained.clone()
    else {
        panic!("expected a chat: {retained:?}");
    };
    let (agent, session) =
        retained_computer_chat(runtime_id.as_deref(), runtime.as_str(), thread.as_deref())
            .expect("built-in cloud chat must round-trip through retained_computer_chat");
    assert_eq!(agent, built_in);
    let session = session.expect("the Server's session id");

    let again = cx
        .update(|window, cx| {
            chats.computer_chat_for_project(
                "proj-builtin",
                root,
                Some(&session),
                &agent,
                None,
                None,
                None,
                Vec::new(),
                false,
                window,
                cx,
            )
        })
        .expect("reopened");
    let conversation = again.conversation().clone();
    settle(cx, "the Server's built-in record restored", &|cx| {
        conversation.read_with(cx, |c, _| c.controller().projection().messages.len() == 2)
    });
    conversation.read_with(cx, |c, _| {
        let presentation = c.presentation().expect("presentation");
        assert_eq!(presentation.session_id.as_deref(), Some(session.as_str()));
    });
    assert_eq!(computer.host.turns.lock().unwrap().len(), 1);
}

/// A chat of the computer's own CLI runs its turn on the computer's Server;
/// reopened from its saved tab, it restores the Server's record of the conversation.
#[gpui::test]
fn a_computer_cli_chat_runs_on_its_server_and_reopens_from_the_servers_record(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let computer = testing::computer(true, &["codex"]);
    let store = cx.update(global_computer_agents);
    cx.update(|cx| testing::install(&store, &computer, cx));
    let mut chats = CloudComputerChats::default();
    chats.register_test_project("proj-bondi");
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
                Some(TestCloudServer::model("codex")),
                None,
                Some(PROMPT.into()),
                Vec::new(),
                false,
                window,
                cx,
            )
        })
        .expect("a chat of Codex");
    let conversation = first.conversation().clone();
    settle(cx, "the Server answered", &|cx| {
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
    let session = session.expect("the Server's session");

    let again = cx
        .update(|window, cx| {
            chats.computer_chat_for_project(
                "proj-bondi",
                root,
                Some(&session),
                &agent,
                None,
                None,
                None,
                Vec::new(),
                false,
                window,
                cx,
            )
        })
        .expect("reopened");
    let conversation = again.conversation().clone();
    settle(cx, "the Server's record restored", &|cx| {
        conversation.read_with(cx, |c, _| c.controller().projection().messages.len() == 2)
    });
    conversation.read_with(cx, |c, _| {
        let presentation = c.presentation().expect("presentation");
        assert_eq!(presentation.session_id.as_deref(), Some(session.as_str()));
        assert_eq!(presentation.runtime_icon_key.as_deref(), Some("codex"));
    });
    assert_eq!(computer.host.turns.lock().unwrap().len(), 1);
}
