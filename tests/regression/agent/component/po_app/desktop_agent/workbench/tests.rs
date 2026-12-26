//! History browser component tests over [`ConversationHistorySource`] and
//! Channel 1 [`ServerHistorySource`].
use crate::agent::contract::dto::{
    CatalogCoverage, RuntimeCatalogEntry, SessionDiscovery, SessionMetadata,
};
use crate::agent::contract::session_port::{
    DurableRunState, ProviderCapability, SessionPortError, SessionSummary,
};
use crate::features::chat_session::{
    ConversationHistorySource, ConversationHistoryState, HistoryBrowser, HistoryBrowserEvent,
};
use po_client::features::chat_session::NativeScanContinuation;
use crate::features::session_ports::{AgentClient, ServerHistorySource, typed};
use crate::wake::Wake;
use puppyone_server::runtime::channel1::{
    ServerAgentExecutor, AgentSessionService, ServerExecutionContext, ServerExecutionOutput,
};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, px};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

type Events = Rc<RefCell<Vec<Value>>>;

fn saved() -> SessionMetadata {
    typed(json!({
        "id": "saved", "runtimeId": "codex", "providerSessionId": "native",
        "title": "Saved design", "workspaceRoot": "/workspace", "terminalState": "idle",
        "createdAt": "2026-09-01T00:00:00Z", "updatedAt": "2026-09-01T00:00:00Z",
    }))
}

fn runtime_entry(id: &str, label: &str) -> RuntimeCatalogEntry {
    typed(json!({
        "descriptor": {"id": id, "displayName": label, "ownership": {"session": "runtime"}},
        "readiness": {"runtimeId": id, "status": "ready", "code": "READY"}
    }))
}

fn setup(
    cx: &mut TestAppContext,
    source: Rc<dyn ConversationHistorySource>,
    enabled: bool,
) -> (Entity<HistoryBrowser>, Events, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::ui::form_input::bind_keys(cx);
    });
    let (view, cx) =
        cx.add_window_view(|window, cx| HistoryBrowser::new(source, enabled, window, cx));
    let events: Events = Rc::default();
    let log = events.clone();
    view.update_in(cx, |_, window, cx| {
        cx.subscribe_in(
            &cx.entity(),
            window,
            move |_, _, event: &HistoryBrowserEvent, _, _| {
                log.borrow_mut().push(match event {
                    HistoryBrowserEvent::Allow => json!({"type": "allow"}),
                    HistoryBrowserEvent::Back => json!({"type": "back"}),
                    HistoryBrowserEvent::Open(target) => json!({
                        "type": "open",
                        "id": target.id,
                        "title": target.title,
                        "runtimeId": target.payload.runtime_id,
                        "sessionId": target.payload.session_id,
                    }),
                });
            },
        )
        .detach();
    });
    draw(cx);
    (view, events, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
    cx.simulate_click(bounds.center(), Modifiers::none());
    draw(cx);
}

type HistoryStateHook = Rc<RefCell<Option<Box<dyn Fn(&mut ConversationHistoryState)>>>>;

#[derive(Clone, Default)]
struct FakeHistorySource {
    state: Rc<RefCell<ConversationHistoryState>>,
    watchers: Rc<RefCell<Vec<Wake>>>,
    refreshes: Rc<Cell<usize>>,
    load_mores: Rc<Cell<usize>>,
    on_refresh: HistoryStateHook,
    on_load_more: HistoryStateHook,
}

impl FakeHistorySource {
    fn new(initial: ConversationHistoryState) -> Self {
        Self {
            state: Rc::new(RefCell::new(initial)),
            ..Self::default()
        }
    }

    fn update(&self, edit: impl FnOnce(&mut ConversationHistoryState)) {
        edit(&mut self.state.borrow_mut());
        for w in self.watchers.borrow().iter() {
            w.notify();
        }
    }
}

impl ConversationHistorySource for FakeHistorySource {
    fn snapshot(&self) -> ConversationHistoryState {
        self.state.borrow().clone()
    }

    fn activate(&self) {}

    fn refresh(&self) {
        self.refreshes.set(self.refreshes.get() + 1);
        if let Some(cb) = self.on_refresh.borrow().as_ref() {
            cb(&mut self.state.borrow_mut());
        }
        for w in self.watchers.borrow().iter() {
            w.notify();
        }
    }

    fn load_more(&self) {
        self.load_mores.set(self.load_mores.get() + 1);
        if let Some(cb) = self.on_load_more.borrow().as_ref() {
            cb(&mut self.state.borrow_mut());
        }
        for w in self.watchers.borrow().iter() {
            w.notify();
        }
    }

    fn watch(&self, wake: Wake) -> Box<dyn FnOnce()> {
        self.watchers.borrow_mut().push(wake);
        Box::new(|| {})
    }
}

#[gpui::test]
fn loading_error_and_refresh_transition_history_browser_cleanly(cx: &mut TestAppContext) {
    let source = FakeHistorySource::new(ConversationHistoryState {
        loading: true,
        ..Default::default()
    });
    *source.on_refresh.borrow_mut() = Some(Box::new(|s| {
        s.loading = false;
        s.loaded = true;
        s.error = None;
        s.sessions = vec![saved()];
    }));
    let (_, _, cx) = setup(cx, Rc::new(source.clone()), true);
    assert!(
        cx.debug_bounds("history-message:Loading chat history")
            .is_some()
    );
    assert!(cx.debug_bounds("history-message:No chat history").is_none());

    source.update(|s| {
        s.loading = false;
        s.loaded = true;
        s.error = Some("Some chat history could not be refreshed.".into());
    });
    cx.run_until_parked();
    draw(cx);
    assert!(
        cx.debug_bounds("history-message:Loading chat history")
            .is_none()
    );
    assert!(
        cx.debug_bounds("history-message:Some chat history could not be refreshed.")
            .is_some()
    );

    click(cx, "history-refresh");
    cx.run_until_parked();
    draw(cx);
    assert_eq!(source.refreshes.get(), 1);
    assert!(cx.debug_bounds("history-option:saved").is_some());
    assert!(
        cx.debug_bounds("history-message:Some chat history could not be refreshed.")
            .is_none()
    );
}

#[gpui::test]
fn clicking_load_more_dispatches_continuation_and_clears_button(cx: &mut TestAppContext) {
    let source = FakeHistorySource::new(ConversationHistoryState {
        sessions: vec![saved()],
        runtimes: vec![runtime_entry("codex", "Codex")],
        loaded: true,
        next_cursors: vec![(
            "codex".into(),
            NativeScanContinuation {
                cursor: "provider-page-2".into(),
                scan_id: "scan-epoch-a".into(),
            },
        )],
        ..Default::default()
    });
    *source.on_load_more.borrow_mut() = Some(Box::new(|s| {
        s.next_cursors.clear();
    }));
    let (_, _, cx) = setup(cx, Rc::new(source.clone()), true);
    click(cx, "history-more");
    cx.run_until_parked();
    draw(cx);
    assert_eq!(source.load_mores.get(), 1);
    assert!(cx.debug_bounds("history-more").is_none());
    assert!(cx.debug_bounds("history-option:saved").is_some());
}

#[gpui::test]
fn native_source_limits_and_catalog_capacity_are_visible_without_hiding_saved_chats(
    cx: &mut TestAppContext,
) {
    let codex_disc: SessionDiscovery = typed(json!({
        "runtimeId": "codex",
        "status": "complete",
        "coverage": "unknown",
        "indexed": 1,
        "warnings": [],
    }));
    let cursor_disc: SessionDiscovery = typed(json!({
        "runtimeId": "cursor",
        "status": "unsupported",
        "coverage": "unknown",
        "indexed": 0,
        "warnings": [],
    }));
    let coverage: CatalogCoverage = typed(json!({
        "truncated": true,
        "capacity": 500,
        "retained": 500,
    }));
    let source = FakeHistorySource::new(ConversationHistoryState {
        sessions: vec![saved()],
        runtimes: vec![
            runtime_entry("codex", "Codex"),
            runtime_entry("cursor", "Cursor"),
        ],
        loaded: true,
        sources: vec![("codex".into(), codex_disc), ("cursor".into(), cursor_disc)],
        catalog_coverage: Some(coverage),
        ..Default::default()
    });
    let (_, _, cx) = setup(cx, Rc::new(source), true);
    assert!(cx.debug_bounds("history-option:saved").is_some());
    assert!(cx.debug_bounds("history-message:No chat history").is_none());
    click(cx, "history-source-summary");
    assert!(
        cx.debug_bounds(
            "history-source-note:Codex: This Agent cannot confirm that its history list is complete."
        )
        .is_some()
    );
    assert!(
        cx.debug_bounds("history-source-note:Cursor: History lookup is not supported.")
            .is_some()
    );
    assert!(
        cx.debug_bounds(
            "history-warning:The local history limit was reached. Some conversations are not retained in this list."
        )
        .is_some()
    );
}

#[gpui::test]
fn channel1_host_history_source_lists_saved_sessions_opens_and_navigates_back(
    cx: &mut TestAppContext,
) {
    struct StaticHistoryExecutor;
    impl ServerAgentExecutor for StaticHistoryExecutor {
        fn providers(&self) -> Vec<ProviderCapability> {
            vec![ProviderCapability::from_catalog(
                "codex",
                "Codex",
                Some("codex".into()),
                vec!["gpt-5.4".into()],
                Vec::new(),
            )]
        }
        fn execute(
            &self,
            _ctx: ServerExecutionContext,
        ) -> Result<ServerExecutionOutput, SessionPortError> {
            Ok(ServerExecutionOutput {
                assistant_text: String::new(),
                tools: Vec::new(),
                state: DurableRunState::Succeeded,
                error_code: None,
            })
        }
        fn list_sessions(
            &self,
            _folder_id: &str,
            _folder_root: Option<&Path>,
            _limit: usize,
        ) -> Result<Option<Vec<SessionSummary>>, SessionPortError> {
            Ok(Some(vec![SessionSummary {
                id: "saved".into(),
                title: Some("Saved design".into()),
                provider_id: Some("codex".into()),
                updated_at: "2026-09-01T00:00:00Z".into(),
                archived: false,
                ..SessionSummary::default()
            }]))
        }
    }

    cx.executor().allow_parking();
    let service = Arc::new(AgentSessionService::new_local(Arc::new(
        StaticHistoryExecutor,
    )));
    let client = AgentClient::duplex_service(
        service,
        "/workspace".into(),
        Arc::new(|_| Some("/workspace".into())),
        crate::agent::contract::session_port::MachineKind::Local,
        Some("/workspace".into()),
    );
    let source = ServerHistorySource::new(client, "/workspace".into());
    let (_, events, cx) = setup(cx, Rc::new(source), true);
    for _ in 0..200 {
        cx.run_until_parked();
        draw(cx);
        if cx.debug_bounds("history-option:saved").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(cx.debug_bounds("history-option:saved").is_some());
    click(cx, "history-option:saved");
    assert_eq!(
        *events.borrow(),
        vec![json!({
            "type": "open",
            "id": "saved",
            "title": "Saved design",
            "runtimeId": "codex",
            "sessionId": "saved"
        })]
    );
    click(cx, "history-back");
    assert_eq!(events.borrow().last().unwrap(), &json!({"type": "back"}));
}
