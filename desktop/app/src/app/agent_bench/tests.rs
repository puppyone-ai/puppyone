use super::*;
use crate::features::chat_session::{AgentChatHistoryPayload, HistoryBrowserEvent, HistoryTarget};
use core::prelude::v1::test;
use gpui::{TestAppContext, VisualTestContext};
use std::path::Path;

/// A workbench whose host is a launcher, as the right sidebar composes them.
fn compose(
    cx: &mut TestAppContext,
) -> (
    Entity<AgentBench>,
    Entity<AgentBenchLauncher>,
    &mut VisualTestContext,
) {
    // These fixtures include real discovery/storage workers.
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let (workbench, cx) = cx.add_window_view(AgentBench::new);
    let launcher = workbench.update_in(cx, |_, window, cx| {
        let weak = cx.weak_entity();
        cx.new(|cx| AgentBenchLauncher::new(weak, window, cx))
    });
    // Keep the same host notification wiring as the production composition.
    workbench.update(cx, |w, cx| {
        w.set_host(Rc::new(launcher.clone()));
        cx.observe(&launcher, |_, _, cx| cx.notify()).detach();
    });
    (workbench, launcher, cx)
}

#[gpui::test]
fn a_history_chat_that_cannot_resume_goes_back_to_the_launcher(cx: &mut TestAppContext) {
    let (workbench, launcher, cx) = compose(cx);
    launcher.update(cx, |l, cx| l.show_local(PathBuf::from("/project"), cx));
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    launcher.update_in(cx, |l, window, cx| {
        let target = HistoryTarget {
            id: "agent:thread-1".into(),
            title: "Saved chat".into(),
            icon_key: None,
            payload: AgentChatHistoryPayload {
                runtime_id: "codex".into(),
                session_id: String::new(),
            },
        };
        l.restore_history_target(0, tab, target, window, cx);
    });
    // The tab stays the launcher; the workbench reports the failure.
    workbench.read_with(cx, |w, _| {
        assert!(w.is_launcher(Path::new("/project"), tab));
        assert_eq!(w.creation_failure_tab(), Some(tab));
    });
    workbench.update(cx, |w, cx| w.clear_creation_failure(cx));
    workbench.read_with(cx, |w, _| assert_eq!(w.creation_failure_tab(), None));
}

#[gpui::test]
fn switch_to_terminal_opens_a_plain_shell_without_starting_an_agent(cx: &mut TestAppContext) {
    let (workbench, launcher, cx) = compose(cx);
    let root = tempfile::tempdir().unwrap();
    workbench.update(cx, |w, _| w.set_global_tabs(true));
    launcher.update(cx, |l, cx| l.show_local(root.path().to_path_buf(), cx));
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    cx.run_until_parked();
    // Offered in the bottom-right corner of a local ADE View launcher whether or not an Agent is chosen.
    let page = cx
        .debug_bounds("launcher-page")
        .expect("local launcher page renders");
    let switch = cx
        .debug_bounds("launcher-switch-terminal")
        .expect("Switch to terminal on a local launcher");
    assert!(
        switch.center().y > page.center().y && switch.center().x > page.center().x,
        "Switch to terminal sits in the bottom-right corner: switch={switch:?} page={page:?}"
    );
    cx.simulate_click(switch.center(), Modifiers::none());
    workbench.update(cx, |w, cx| {
        assert!(!w.is_launcher(root.path(), tab));
        assert!(w.active_item_view(ItemKind::Terminal).is_some());
        assert!(w.active_item_view(ItemKind::Chat).is_none());
        w.shutdown(cx);
    });
}

#[gpui::test]
fn the_shell_launcher_refuses_a_33rd_terminal(cx: &mut TestAppContext) {
    let (workbench, launcher, cx) = compose(cx);
    launcher.update(cx, |l, cx| l.show_local(PathBuf::from("/project"), cx));
    workbench.update(cx, |w, cx| {
        for n in 0..32 {
            w.lab_retained(
                RetainedItem::Terminal {
                    title: format!("t{n}"),
                    runtime: None,
                },
                cx,
            );
        }
        assert!(
            !w.can_create(ItemKind::Terminal),
            "32 terminals per project"
        );
    });
    // The shell launcher refuses rather than starting a 33rd PTY.
    launcher.update_in(cx, |l, window, cx| l.launch(0, None, None, window, cx));
    workbench.read_with(cx, |w, cx| {
        assert_eq!(w.open_resources(ItemKind::Terminal, cx).len(), 0);
        assert_eq!(w.tab_count(), 32);
    });
}

#[gpui::test]
fn a_hosted_location_offers_its_agent_only(cx: &mut TestAppContext) {
    let (_, launcher, cx) = compose(cx);
    launcher.update(cx, |l, cx| {
        l.show_local(PathBuf::from("/project"), cx);
        assert!(!l.is_hosted());
        assert!(
            l.visible_installations()
                .iter()
                .all(|i| i.id != crate::features::cloud::hosted_installation().id)
        );
    });
}

#[gpui::test]
fn allowing_history_records_permission_and_enables_its_browser_once(cx: &mut TestAppContext) {
    use crate::features::chat_session::{ConversationHistorySource, ConversationHistoryState};
    use std::cell::Cell;
    struct Source(Rc<Cell<usize>>);
    impl ConversationHistorySource for Source {
        fn snapshot(&self) -> ConversationHistoryState {
            ConversationHistoryState::default()
        }
        fn activate(&self) {
            self.0.set(self.0.get() + 1);
        }
        fn refresh(&self) {
            panic!("permission alone must not refresh the source")
        }
        fn watch(&self, _: Wake) -> Box<dyn FnOnce()> {
            Box::new(|| {})
        }
    }
    let (workbench, launcher, cx) = compose(cx);
    let prefs = cx.update(|_, cx| cx.new(|_| PreferencesStore::memory()));
    assert!(!prefs.read_with(cx, |p, _| p.state.local_agents.chat_history_discovery));
    let root = tempfile::tempdir().unwrap();
    launcher.update(cx, |l, cx| {
        l.set_preference_store(prefs.clone(), cx);
        l.show_local(root.path().to_path_buf(), cx);
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    let calls = Rc::new(Cell::new(0));
    let browser = launcher.update_in(cx, |l, window, cx| {
        let browser =
            cx.new(|cx| HistoryBrowser::new(Rc::new(Source(calls.clone())), false, window, cx));
        l.install_history(tab, browser.clone(), window, cx);
        browser
    });
    cx.run_until_parked();
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    assert_eq!(calls.get(), 0);
    let bounds = cx
        .debug_bounds("history-permission-allow")
        .expect("permission renders in the launcher tab");
    cx.simulate_click(bounds.center(), Modifiers::none());
    cx.run_until_parked();
    assert!(prefs.read_with(cx, |p, _| p.state.local_agents.chat_history_discovery));
    assert!(browser.read_with(cx, |b, _| b.enabled()));
    assert_eq!(calls.get(), 1);
    // Re-observing the shared permission does not reactivate this browser.
    launcher.update(cx, |l, cx| l.sync_history(cx));
    assert_eq!(calls.get(), 1);
    assert!(workbench.read_with(cx, |w, _| w.is_launcher(root.path(), tab)));
}

#[gpui::test]
fn history_restore_respects_the_chat_limit_before_preparing_a_native_session(
    cx: &mut TestAppContext,
) {
    let (workbench, launcher, cx) = compose(cx);
    let root = tempfile::tempdir().unwrap();
    launcher.update(cx, |l, cx| l.show_local(root.path().to_path_buf(), cx));
    workbench.update(cx, |w, cx| {
        for n in 0..8 {
            w.lab_retained(
                RetainedItem::Chat {
                    runtime:
                        crate::agent::connections::legacy_runtime_registry::Runtime::from_static(
                            "codex",
                        )
                        .to_provider_id(),
                    thread: None,
                    title: format!("chat {n}"),
                    runtime_id: Some("codex".into()),
                },
                cx,
            );
        }
        assert!(!w.can_create(ItemKind::Chat));
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    launcher.update_in(cx, |l, window, cx| {
        l.restore_history_target(
            0,
            tab,
            HistoryTarget {
                id: "saved".into(),
                title: "Saved".into(),
                icon_key: None,
                // Admission must refuse even before target validation can report a failure.
                payload: AgentChatHistoryPayload {
                    runtime_id: "codex".into(),
                    session_id: String::new(),
                },
            },
            window,
            cx,
        );
    });
    workbench.read_with(cx, |w, _| {
        assert_eq!(w.tab_count(), 9);
        assert!(w.is_launcher(root.path(), tab));
        assert_eq!(
            w.creation_failure_tab(),
            None,
            "capacity refusal must not start target preparation"
        );
    });
}

#[gpui::test]
fn a_pending_history_preparation_blocks_terminal_launch_in_the_same_tab(cx: &mut TestAppContext) {
    let (workbench, launcher, cx) = compose(cx);
    let root = tempfile::tempdir().unwrap();
    launcher.update(cx, |l, cx| l.show_local(root.path().to_path_buf(), cx));
    let (tab, permit) = workbench.update(cx, |w, cx| {
        let tab = w.new_launcher_tab(0, cx).unwrap();
        let permit = w.reserve_creation(ItemKind::Chat, tab, cx).unwrap();
        (tab, permit)
    });
    launcher.update_in(cx, |l, window, cx| l.launch(0, Some(tab), None, window, cx));
    workbench.update(cx, |w, cx| {
        assert!(w.is_launcher(root.path(), tab));
        assert!(w.creation_is_current(&permit));
        assert_eq!(w.open_resources(ItemKind::Terminal, cx).len(), 0);
        assert_eq!(w.tab_count(), 1);
        w.cancel_creation(permit, cx);
        assert!(w.launcher_available(root.path(), tab));
    });
}

fn empty_hosted_history(dir: &Path) -> std::sync::Arc<crate::features::cloud::Hub> {
    use crate::workspace::cloud::agent::{Client, Error, Event, Transport};
    struct NoRequests;
    impl Transport for NoRequests {
        fn request(
            &self,
            _: crate::cloud::auth::model::ApiRequest,
        ) -> Result<serde_json::Value, Error> {
            panic!("history admission must not allocate or query a hosted conversation")
        }
        fn events(
            &self,
            _: &str,
            _: u64,
            _: &crate::cloud::auth::Cancellation,
        ) -> Result<Vec<Event>, Error> {
            panic!("history admission must not observe a hosted conversation")
        }
    }
    crate::features::cloud::Hub::new(
        Client::new(
            std::sync::Arc::new(NoRequests),
            "project-a".into(),
            "workbench-a".into(),
        ),
        "admission-fixture".into(),
        dir.to_path_buf(),
        Box::new(|| {}),
    )
}

#[gpui::test]
fn missing_hosted_history_stays_on_the_launcher_instead_of_creating_a_new_chat(
    cx: &mut TestAppContext,
) {
    let (workbench, launcher, cx) = compose(cx);
    let root = tempfile::tempdir().unwrap();
    let receipts = tempfile::tempdir().unwrap();
    launcher.update(cx, |l, cx| {
        l.show_local(root.path().to_path_buf(), cx);
        l.open_hub_for_test(empty_hosted_history(receipts.path()));
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    let target = HistoryTarget {
        id: "removed-session".into(),
        title: "Saved".into(),
        icon_key: None,
        payload: AgentChatHistoryPayload {
            runtime_id: "cloud-pi".into(),
            session_id: "removed-session".into(),
        },
    };
    launcher.update_in(cx, |l, window, cx| {
        l.history_event(tab, &HistoryBrowserEvent::Open(target), window, cx);
    });
    workbench.read_with(cx, |w, _| {
        assert!(
            w.is_launcher(root.path(), tab),
            "a missing locator must never become a new conversation"
        );
        assert_eq!(w.creation_failure_tab(), Some(tab));
        assert!(
            w.can_create(ItemKind::Chat),
            "failure releases the preparation"
        );
    });
    assert_eq!(receipts.path().read_dir().unwrap().count(), 0);
}

#[gpui::test]
fn hosted_history_obeys_the_chat_limit_before_allocating_receipts(cx: &mut TestAppContext) {
    let (workbench, launcher, cx) = compose(cx);
    let root = tempfile::tempdir().unwrap();
    let receipts = tempfile::tempdir().unwrap();
    launcher.update(cx, |l, cx| {
        l.show_local(root.path().to_path_buf(), cx);
        l.open_hub_for_test(empty_hosted_history(receipts.path()));
    });
    let tab = workbench.update(cx, |w, cx| {
        for n in 0..8 {
            w.lab_retained(
                RetainedItem::Chat {
                    runtime:
                        crate::agent::connections::legacy_runtime_registry::Runtime::from_static(
                            "codex",
                        )
                        .to_provider_id(),
                    thread: None,
                    title: format!("chat {n}"),
                    runtime_id: Some("codex".into()),
                },
                cx,
            );
        }
        w.new_launcher_tab(0, cx).unwrap()
    });
    let target = HistoryTarget {
        id: "saved-session".into(),
        title: "Saved".into(),
        icon_key: None,
        payload: AgentChatHistoryPayload {
            runtime_id: "cloud-pi".into(),
            session_id: "saved-session".into(),
        },
    };
    launcher.update_in(cx, |l, window, cx| {
        l.history_event(tab, &HistoryBrowserEvent::Open(target), window, cx)
    });
    workbench.read_with(cx, |w, _| {
        assert!(w.is_launcher(root.path(), tab));
        assert_eq!(w.creation_failure_tab(), None);
        assert_eq!(w.tab_count(), 9);
    });
    assert_eq!(receipts.path().read_dir().unwrap().count(), 0);
}

/// `delays compact feedback outside the Agent list, adds results
/// immediately`, `does not flash a fast cached result`, `Refreshing
/// agents…`, `silences discovery failure`, `preserves usable rows and
/// manual refresh after a silent failure`, `keeps both frames available
/// when a prior Shell start reports an error`: discovery says nothing for
/// its first 200ms, then checks (or refreshes) between the found Agents and
/// the bundled one; found Agents show at once; a failure or an empty result
/// says nothing; every row stays usable throughout, and Scan again works
/// whenever no scan is running.
#[gpui::test]
fn discovery_feedback_waits_names_a_refresh_and_never_takes_a_row_away(cx: &mut TestAppContext) {
    use crate::agent::connections::legacy_runtime_registry::Runtime;
    use crate::platform::local_agent_setup::{Observation, ObservationFailure, ObservationStatus};
    use std::time::Instant;
    let (workbench, launcher, cx) = compose(cx);
    launcher.update(cx, |l, cx| l.show_local(PathBuf::from("/project"), cx));
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    let slot = LauncherSlot::Tab(tab);
    let installation = |runtime, id, label: &str| Installation {
        runtime,
        id,
        label: label.into(),
        executable: PathBuf::from(format!("/fixture/{id}")),
        chat: true,
    };
    let codex = installation(Runtime::from_static("codex"), "codex", "Codex");
    let bundled = installation(
        Runtime::PUPPYONE,
        agents::BUILT_IN_AGENT_ID,
        agents::BUILT_IN_AGENT_LABEL,
    );
    let set =
        |cx: &mut VisualTestContext,
         f: &dyn Fn(&mut AgentBenchLauncher, &mut Context<AgentBenchLauncher>)| {
            launcher.update(cx, |l, cx| {
                l.discovery_override = true;
                f(l, cx);
                cx.notify();
            });
            cx.update(|w, cx| {
                w.draw(cx).clear(cx);
            });
        };
    let top = |cx: &mut VisualTestContext, selector: &'static str| {
        cx.debug_bounds(selector).map(|b| b.top())
    };
    let label = |cx: &mut VisualTestContext| launcher.read_with(cx, |l, _| l.discovery_label());
    set(cx, &|l, cx| {
        l.installations = vec![bundled.clone()];
        l.scanning = true;
        l.refreshing = false;
        l.scan_started = Some(Instant::now());
        l.set_picker_open(slot, true, cx);
    });
    assert_eq!(top(cx, "launcher-discovery"), None);
    assert!(
        top(cx, "launcher-agent-puppyone-agent").is_some() && top(cx, "launcher-shell").is_some()
    );
    set(cx, &|l, cx| {
        l.scan_started = Some(Instant::now() - std::time::Duration::from_millis(200));
        l.installations = vec![codex.clone(), bundled.clone()];
        l.set_picker_open(slot, true, cx);
    });
    assert_eq!(label(cx), Some("terminal.launcher.detecting"));
    let (agent, built_in) = (
        top(cx, "launcher-agent-codex").unwrap(),
        top(cx, "launcher-agent-puppyone-agent").unwrap(),
    );
    assert!(agent < built_in);
    // The composer's trigger never spins: what discovery is doing shows in
    // the open menu only, and the trigger keeps its words.
    assert!(cx.debug_bounds("launcher-agent-picker").is_some());
    assert_eq!(top(cx, "launcher-discovery"), None);
    // A scan that is running is the one Scan again would ask for.
    let store = cx.update(|_, cx| crate::features::local_agents::installation_store(cx));
    let deadline = Instant::now() + std::time::Duration::from_secs(10);
    while store.read_with(cx, |s, _| s.scanning) {
        assert!(Instant::now() < deadline, "the first scan did not settle");
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let scans = Rc::new(std::cell::Cell::new(0));
    let _watch = cx.update(|_, cx| {
        let scans = scans.clone();
        let mut was = false;
        cx.observe(&store, move |store, cx| {
            let now = store.read(cx).scanning;
            if now && !was {
                scans.set(scans.get() + 1);
            }
            was = now;
        })
    });
    set(cx, &|l, cx| l.set_picker_open(slot, false, cx));
    let scan = cx.debug_bounds("launcher-scan").unwrap().center();
    cx.simulate_click(scan, Modifiers::none());
    assert_eq!(scans.get(), 0);
    set(cx, &|l, _| l.scanning = false);
    assert_eq!(top(cx, "launcher-discovery"), None);
    set(cx, &|l, cx| {
        l.scanning = true;
        l.refreshing = true;
        l.scan_started = Some(Instant::now() - std::time::Duration::from_millis(200));
        l.set_picker_open(slot, true, cx);
    });
    assert_eq!(label(cx), Some("terminal.launcher.refreshing"));
    assert!(top(cx, "launcher-agent-codex").is_some());
    // A failed scan says nothing, keeps every row, and can be asked again.
    set(cx, &|l, cx| {
        l.scanning = false;
        l.refreshing = false;
        l.set_picker_open(slot, true, cx);
        l.observations = vec![Observation {
            id: "codex".into(),
            status: ObservationStatus::Failed,
            failure: Some(ObservationFailure::Product),
        }];
        l.set_launch_error(slot, "The Agent could not start.".into(), cx);
    });
    assert_eq!(top(cx, "launcher-discovery"), None);
    assert!(top(cx, "launcher-error").is_some());
    for row in [
        "launcher-agent-codex",
        "launcher-agent-puppyone-agent",
        "launcher-shell",
    ] {
        assert!(top(cx, row).is_some(), "{row}");
    }
    set(cx, &|l, cx| l.set_picker_open(slot, false, cx));
    let scan = cx.debug_bounds("launcher-scan").unwrap().center();
    cx.simulate_click(scan, Modifiers::none());
    assert!(scans.get() > 0, "Scan again asks for a new scan");
}

/// Showing the launcher reads no Agent: no model check and no prepared chat
/// until the person asks. Opening the session menu checks the active Agent;
/// one that needs a sign-in wears a "!" on the composer's trigger and on its
/// mark in the rail, and its card offers the sign-in in place of models.
#[gpui::test]
fn agents_are_checked_only_when_asked_and_a_missing_sign_in_shows_a_mark(
    cx: &mut TestAppContext,
) {
    use crate::agent::connections::legacy_runtime_registry::Runtime;
    use crate::agent::contract::dto::{RuntimeInspection, RuntimeReadiness};

    crate::localization::set_current("en");
    let (workbench, launcher, cx) = compose(cx);
    cx.update(|window, _| window.activate_window());
    let prefs = cx.update(|_, cx| {
        cx.new(|_| {
            let mut store = PreferencesStore::memory();
            store.state.agent_routing = store.state.agent_routing.select_runtime(Some("cursor"));
            store
        })
    });
    let installation = |runtime, id, label: &str| Installation {
        runtime,
        id,
        label: label.into(),
        executable: PathBuf::from(format!("/fixture/{id}")),
        chat: true,
    };
    launcher.update(cx, |l, cx| {
        l.set_preference_store(prefs.clone(), cx);
        l.show_local(PathBuf::from("/project"), cx);
        l.discovery_override = true;
        l.scanning = false;
        l.installations = vec![
            installation(Runtime::from_static("codex"), "codex", "Codex"),
            installation(Runtime::from_static("cursor"), "cursor", "Cursor"),
        ];
        cx.notify();
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    let draw = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|w, cx| w.draw(cx).clear(cx));
    };
    let click = |cx: &mut VisualTestContext, selector: &'static str| {
        let bounds = cx.debug_bounds(selector).expect(selector);
        cx.simulate_click(bounds.center(), Modifiers::none());
        draw(cx);
    };
    let checks = |cx: &mut VisualTestContext| launcher.read_with(cx, |l, _| l.model_checks.clone());
    draw(cx);
    draw(cx);

    // Opening the app and showing the launcher ask no Agent anything.
    assert!(checks(cx).is_empty(), "showing the launcher checks no Agent");
    assert!(cx.debug_bounds("launcher-agent-picker-attention").is_none());

    // The person opens the session menu: that one moment reads Cursor.
    click(cx, "launcher-agent-picker");
    assert_eq!(checks(cx), vec!["cursor".to_owned()]);

    // The check found Cursor signed out.
    let book = launcher.read_with(cx, |l, _| l.book.clone());
    book.update(cx, |book, cx| {
        let readiness = RuntimeReadiness {
            status: "installed-not-authenticated".into(),
            code: "AUTHENTICATION_EXPIRED".into(),
            message: "Cursor Agent's local sign-in has expired.".into(),
            ..Default::default()
        };
        let inspection = RuntimeInspection {
            readiness: Some(readiness),
            ..Default::default()
        };
        book.record("cursor", Ok(inspection), cx);
    });
    draw(cx);
    assert!(
        cx.debug_bounds("launcher-agent-picker-attention").is_some(),
        "the trigger wears the mark"
    );
    assert!(cx.debug_bounds("launcher-agent-cursor-attention").is_some());
    assert!(cx.debug_bounds("launcher-agent-codex-attention").is_none());
    assert!(cx.debug_bounds("launcher-sign-in").is_some(), "sign-in card");
    assert!(cx.debug_bounds("launcher-model-0").is_none());

    // Its button opens Cursor's own sign-in in a terminal beside the
    // launcher; with no folder to open one in, it checks Cursor again.
    click(cx, "launcher-setup-action");
    assert_eq!(checks(cx), vec!["cursor".to_owned(), "cursor".to_owned()]);

    // Choosing Codex, which nothing marks, reads Codex; the trigger is calm.
    launcher.update(cx, |l, cx| l.select_agent_live(LauncherSlot::Tab(tab), "codex".into(), cx));
    draw(cx);
    assert_eq!(checks(cx).last().map(String::as_str), Some("codex"));
    assert!(cx.debug_bounds("launcher-agent-picker-attention").is_none());
}

/// `supports a standalone Chat launcher without exposing the Shell frame`:
/// a hosted Project's launcher offers its Agent only — no shell, no local
/// discovery to scan or to wait on.
#[gpui::test]
fn a_hosted_launcher_offers_its_agent_without_a_shell_or_local_discovery(cx: &mut TestAppContext) {
    use crate::cloud::auth::{Cancellation, model::ApiRequest};
    use crate::features::cloud::Hub;
    use crate::workspace::cloud::agent::{Client, Error, Event, Transport};
    struct Offline;
    impl Transport for Offline {
        fn request(&self, _: ApiRequest) -> Result<serde_json::Value, Error> {
            Err(Error {
                status: None,
                code: None,
                request_id: None,
                unknown: false,
                message: "offline".into(),
            })
        }
        fn events(&self, _: &str, _: u64, _: &Cancellation) -> Result<Vec<Event>, Error> {
            Ok(vec![])
        }
    }
    let (workbench, launcher, cx) = compose(cx);
    let dir = tempfile::tempdir().unwrap();
    let hub = Hub::new(
        Client::new(Arc::new(Offline), "project-a".into(), "wb-1".into()),
        "puppyone-cloud://test/hosted-launcher".into(),
        dir.path().to_path_buf(),
        Box::new(|| {}),
    );
    launcher.update(cx, |l, cx| {
        l.open_hub_for_test(hub);
        l.show(PathBuf::from("hosted-launcher"), cx);
        l.discovery_override = true;
        l.scanning = true;
        l.scan_started = Some(std::time::Instant::now() - std::time::Duration::from_secs(1));
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    launcher.update(cx, |l, cx| {
        l.set_picker_open(LauncherSlot::Tab(tab), true, cx);
    });
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    let hosted: &'static str = Box::leak(
        format!(
            "launcher-agent-{}",
            crate::features::cloud::hosted_installation().id
        )
        .into_boxed_str(),
    );
    assert!(cx.debug_bounds(hosted).is_some());
    for absent in ["launcher-shell", "launcher-scan", "launcher-discovery"] {
        assert!(cx.debug_bounds(absent).is_none(), "{absent}");
    }
    assert_eq!(launcher.read_with(cx, |l, _| l.discovery_label()), None);
}

#[gpui::test]
fn cloud_launcher_picker_shows_personal_byo_agents_sign_in_and_models(cx: &mut TestAppContext) {
    use crate::cloud::auth::{Cancellation, model::ApiRequest};
    use crate::features::cloud::Hub;
    use crate::workspace::cloud::agent::{Client, Error, Event, Transport};
    use crate::workspace::cloud::personal_agent::{
        CliAgentId, CloudCliModel, DiscoveredCloudCliAgent, PersonalAgentWorkbench,
    };
    use serde_json::Value;

    struct Offline;
    impl Transport for Offline {
        fn request(&self, _: ApiRequest) -> Result<Value, Error> {
            Err(Error {
                status: None,
                code: None,
                request_id: None,
                unknown: false,
                message: "offline".into(),
            })
        }
        fn events(&self, _: &str, _: u64, _: &Cancellation) -> Result<Vec<Event>, Error> {
            Ok(vec![])
        }
    }

    let (workbench, launcher, cx) = compose(cx);
    let dir = tempfile::tempdir().unwrap();
    let hub = Hub::new(
        Client::new(Arc::new(Offline), "project-byo".into(), "wb-1".into()),
        "puppyone-cloud://test/byo-launcher".into(),
        dir.path().to_path_buf(),
        Box::new(|| {}),
    );
    launcher.update(cx, |l, cx| {
        l.open_hub_for_test(hub);
        l.show(PathBuf::from("byo-launcher"), cx);
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    // Seed logged-out Codex so opening the picker shows the OAuth sign-in action.
    cx.update(|_, cx| {
        crate::features::cloud::global_personal_agent(cx).update(cx, |store, cx| {
            store.seed_for_test(
                "project-byo",
                PersonalAgentWorkbench {
                    id: "wb-personal".into(),
                    state: "running".into(),
                    ..Default::default()
                },
                vec![
                    DiscoveredCloudCliAgent {
                        id: "codex".into(),
                        name: "Codex".into(),
                        tier: 1,
                        installed: true,
                        installable: false,
                        auth_state: "logged_out".into(),
                        models: vec![],
                        ..Default::default()
                    },
                    // The computer's catalog lists the others as installable.
                    DiscoveredCloudCliAgent {
                        id: "claude".into(),
                        name: "Claude Code".into(),
                        tier: 1,
                        installable: true,
                        auth_state: "not_installed".into(),
                        ..Default::default()
                    },
                    DiscoveredCloudCliAgent {
                        id: "copilot".into(),
                        name: "GitHub Copilot".into(),
                        tier: 1,
                        installable: true,
                        auth_state: "not_installed".into(),
                        ..Default::default()
                    },
                ],
                cx,
            );
            store.select_agent("project-byo", Some(CliAgentId::Codex), cx);
        });
    });
    launcher.update(cx, |l, cx| {
        l.set_picker_open(LauncherSlot::Tab(tab), true, cx);
    });
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    assert!(
        cx.debug_bounds("launcher-agent-puppyone-cloud-agent")
            .is_some()
    );
    assert!(cx.debug_bounds("launcher-agent-codex").is_some());
    assert!(cx.debug_bounds("launcher-agent-claude").is_some());
    assert!(cx.debug_bounds("launcher-agent-github-copilot").is_some());
    assert!(cx.debug_bounds("cloud-byo-sign-in").is_some());
    let sign_in = cx.debug_bounds("launcher-setup-action").unwrap().center();

    // The card's one button asks for the sign-in and closes the menu.
    cx.simulate_click(sign_in, Modifiers::none());
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    assert!(!launcher.read_with(cx, |l, _| l.is_picker_open(LauncherSlot::Tab(tab))));
    let requested = cx.update(|_, cx| {
        crate::features::cloud::global_personal_agent(cx)
            .read(cx)
            .project("project-byo")
            .and_then(|p| p.sign_in_requested)
    });
    assert_eq!(requested, Some(CliAgentId::Codex));

    // Once signed in, Codex lists real discovered models instead of the sign-in card.
    cx.update(|_, cx| {
        crate::features::cloud::global_personal_agent(cx).update(cx, |store, cx| {
            store.seed_for_test(
                "project-byo",
                PersonalAgentWorkbench {
                    id: "wb-personal".into(),
                    state: "running".into(),
                    ..Default::default()
                },
                vec![DiscoveredCloudCliAgent {
                    id: "codex".into(),
                    name: "Codex".into(),
                    tier: 1,
                    installed: true,
                    installable: false,
                    auth_state: "logged_in".into(),
                    models: vec![CloudCliModel {
                        id: "gpt-5.4".into(),
                        label: "GPT-5.4".into(),
                        reasoning: vec!["low".into(), "medium".into(), "high".into()],
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                cx,
            );
        });
    });
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    launcher.update(cx, |l, cx| {
        l.set_picker_open(LauncherSlot::Tab(tab), true, cx);
    });
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("launcher-model-0").is_some());
    assert!(cx.debug_bounds("cloud-byo-sign-in").is_none());
}

#[gpui::test]
fn cloud_launcher_shows_one_status_row_under_the_composer_until_ready(cx: &mut TestAppContext) {
    use crate::cloud::auth::{Cancellation, model::ApiRequest};
    use crate::features::cloud::Hub;
    use crate::workspace::cloud::agent::{Client, Error, Event, Transport};
    use crate::workspace::cloud::personal_agent::{
        CliAgentId, DiscoveredCloudCliAgent, PersonalAgentWorkbench,
    };
    use serde_json::Value;

    struct Offline;
    impl Transport for Offline {
        fn request(&self, _: ApiRequest) -> Result<Value, Error> {
            Err(Error {
                status: None,
                code: None,
                request_id: None,
                unknown: false,
                message: "offline".into(),
            })
        }
        fn events(&self, _: &str, _: u64, _: &Cancellation) -> Result<Vec<Event>, Error> {
            Ok(vec![])
        }
    }

    let (workbench, launcher, cx) = compose(cx);
    let dir = tempfile::tempdir().unwrap();
    let hub = Hub::new(
        Client::new(
            Arc::new(Offline),
            "project-setup-card".into(),
            "wb-1".into(),
        ),
        "puppyone-cloud://test/setup-card".into(),
        dir.path().to_path_buf(),
        Box::new(|| {}),
    );
    launcher.update(cx, |l, cx| {
        l.open_hub_for_test(hub);
        l.show(PathBuf::from("setup-card"), cx);
    });
    let _tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();

    // 1. Installed but needs_auth -> one row under the composer with the sign-in.
    cx.update(|_, cx| {
        crate::features::cloud::global_personal_agent(cx).update(cx, |store, cx| {
            store.seed_for_test(
                "project-setup-card",
                PersonalAgentWorkbench {
                    id: "wb-p".into(),
                    state: "running".into(),
                    ..Default::default()
                },
                vec![DiscoveredCloudCliAgent {
                    id: "codex".into(),
                    name: "Codex".into(),
                    tier: 1,
                    installed: true,
                    installable: true,
                    wanted_version: Some("0.174.0".into()),
                    auth_state: "needs_auth".into(),
                    auth_methods: vec!["device_code".into(), "loopback".into()],
                    ..Default::default()
                }],
                cx,
            );
            store.select_agent("project-setup-card", Some(CliAgentId::Codex), cx);
        });
    });
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    let row = cx.debug_bounds("cloud-status-row").expect("status row");
    let composer = cx
        .debug_bounds("launcher-agent-picker")
        .expect("composer trigger");
    assert!(
        row.top() > composer.bottom(),
        "the row sits under the composer"
    );
    assert!(cx.debug_bounds("cloud-status-sign-in").is_some());
    assert!(cx.debug_bounds("cloud-setup-step-1").is_none());

    // 2. auth_state == unknown -> checking + retry, never a sign-in button.
    cx.update(|_, cx| {
        crate::features::cloud::global_personal_agent(cx).update(cx, |store, cx| {
            store.seed_for_test(
                "project-setup-card",
                PersonalAgentWorkbench {
                    id: "wb-p".into(),
                    state: "running".into(),
                    ..Default::default()
                },
                vec![DiscoveredCloudCliAgent {
                    id: "codex".into(),
                    name: "Codex".into(),
                    tier: 1,
                    installed: true,
                    installable: true,
                    auth_state: "unknown".into(),
                    ..Default::default()
                }],
                cx,
            );
        });
    });
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("cloud-status-row").is_some());
    assert!(cx.debug_bounds("cloud-status-retry").is_some());
    assert!(cx.debug_bounds("cloud-status-sign-in").is_none());

    // 3. Signed in with models -> the row goes away.
    cx.update(|_, cx| {
        crate::features::cloud::global_personal_agent(cx).update(cx, |store, cx| {
            store.seed_for_test(
                "project-setup-card",
                PersonalAgentWorkbench {
                    id: "wb-p".into(),
                    state: "running".into(),
                    ..Default::default()
                },
                vec![DiscoveredCloudCliAgent {
                    id: "codex".into(),
                    name: "Codex".into(),
                    tier: 1,
                    installed: true,
                    installable: true,
                    auth_state: "logged_in".into(),
                    models: vec![crate::workspace::cloud::personal_agent::CloudCliModel {
                        id: "gpt-5.4".into(),
                        label: "GPT-5.4".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                cx,
            );
        });
    });
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("cloud-status-row").is_none());
}

#[gpui::test]
fn a_message_sent_before_sign_in_waits_and_goes_out_once_signed_in(cx: &mut TestAppContext) {
    use crate::cloud::auth::{Cancellation, model::ApiRequest};
    use crate::features::cloud::Hub;
    use crate::workspace::cloud::agent::{Client, Error, Event, Transport};
    use crate::workspace::cloud::personal_agent::{
        CliAgentId, CloudCliModel, DiscoveredCloudCliAgent, PersonalAgentWorkbench,
    };
    use serde_json::Value;

    struct Offline;
    impl Transport for Offline {
        fn request(&self, _: ApiRequest) -> Result<Value, Error> {
            Err(Error {
                status: None,
                code: None,
                request_id: None,
                unknown: false,
                message: "offline".into(),
            })
        }
        fn events(&self, _: &str, _: u64, _: &Cancellation) -> Result<Vec<Event>, Error> {
            Ok(vec![])
        }
    }
    const PROJECT: &str = "project-auto-send";
    let (workbench, launcher, cx) = compose(cx);
    let dir = tempfile::tempdir().unwrap();
    let hub = Hub::new(
        Client::new(Arc::new(Offline), PROJECT.into(), "wb-1".into()),
        "puppyone-cloud://test/auto-send".into(),
        dir.path().to_path_buf(),
        Box::new(|| {}),
    );
    launcher.update(cx, |l, cx| {
        l.open_hub_for_test(hub);
        l.show(PathBuf::from("auto-send"), cx);
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    let slot = LauncherSlot::Tab(tab);
    let seed = |cx: &mut VisualTestContext, auth: &str, models: Vec<CloudCliModel>| {
        cx.update(|_, cx| {
            crate::features::cloud::global_personal_agent(cx).update(cx, |store, cx| {
                store.seed_for_test(
                    PROJECT,
                    PersonalAgentWorkbench {
                        id: "wb-p".into(),
                        state: "running".into(),
                        ..Default::default()
                    },
                    vec![
                        DiscoveredCloudCliAgent {
                            id: "codex".into(),
                            name: "Codex".into(),
                            tier: 1,
                            installed: true,
                            installable: true,
                            auth_state: auth.into(),
                            auth_methods: vec!["device_code".into()],
                            models,
                            ..Default::default()
                        },
                        DiscoveredCloudCliAgent {
                            id: "claude".into(),
                            name: "Claude Code".into(),
                            tier: 1,
                            installable: true,
                            auth_state: "not_installed".into(),
                            ..Default::default()
                        },
                    ],
                    cx,
                );
            });
        });
    };
    let select = |cx: &mut VisualTestContext, cli: CliAgentId| {
        cx.update(|_, cx| {
            crate::features::cloud::global_personal_agent(cx)
                .update(cx, |store, cx| store.select_agent(PROJECT, Some(cli), cx));
        });
    };
    let send = |cx: &mut VisualTestContext, text: &str| {
        launcher.update_in(cx, |l, w, cx| {
            let input = l.ensure_page_input(slot, 0, Some(tab), w, cx);
            input.update(cx, |i, cx| {
                i.set_text("", cx);
                i.insert_text(text, w, cx);
            });
            l.submit_hero(slot, 0, Some(tab), w, cx);
        });
    };
    let text = |cx: &mut VisualTestContext| {
        launcher.update_in(cx, |l, w, cx| {
            let input = l.ensure_page_input(slot, 0, Some(tab), w, cx);
            input.read(cx).current_text(cx)
        })
    };
    let waiting = |cx: &mut VisualTestContext| {
        launcher.read_with(cx, |l, _| l.has_pending_byo_send(slot, PROJECT))
    };

    seed(cx, "logged_out", vec![]);
    select(cx, CliAgentId::Codex);

    // Sent before Codex is signed in here: the text stays, the send waits,
    // and the send itself asks for the sign-in.
    send(cx, "Fix the flaky test");
    assert_eq!(text(cx), "Fix the flaky test");
    assert!(waiting(cx));
    let requested = cx.update(|_, cx| {
        crate::features::cloud::global_personal_agent(cx)
            .read(cx)
            .project(PROJECT)
            .and_then(|p| p.sign_in_requested)
    });
    assert_eq!(requested, Some(CliAgentId::Codex));

    // Choosing another Agent drops the waiting send; the text stays.
    select(cx, CliAgentId::Claude);
    assert!(!waiting(cx));
    assert_eq!(text(cx), "Fix the flaky test");

    // Back on Codex, send again; once Codex is signed in it goes out alone.
    select(cx, CliAgentId::Codex);
    send(cx, "Fix the flaky test");
    assert!(waiting(cx));
    seed(
        cx,
        "logged_in",
        vec![CloudCliModel {
            id: "gpt-5.4".into(),
            label: "GPT-5.4".into(),
            is_default: true,
            ..Default::default()
        }],
    );
    cx.run_until_parked();
    assert!(!waiting(cx), "the waiting send went out");
    assert_eq!(text(cx), "", "the composer was emptied by the send");
}

/// `uses detected ... and keeps Terminal in the same launch group`,
/// `switches the same frame to Chat recipes`, `renders only detected ids`,
/// `keeps local feedback and setup above bundled Agents`: one group lists
/// the detected Agents in catalog order, then setup for those not found,
/// then the Built-in Agent, then the terminal, whether or not discovery
/// failed; an Agent that was not detected has no row.
#[gpui::test]
fn detected_agents_then_setup_then_the_built_in_and_the_terminal(cx: &mut TestAppContext) {
    use crate::platform::local_agent_setup::companion::Presence;
    use crate::platform::local_agent_setup::{Observation, ObservationFailure, ObservationStatus};
    let (workbench, launcher, cx) = compose(cx);
    let cursor_supported = crate::platform::local_agent_setup::route("cursor").is_some_and(|r| {
        r.platforms
            .contains(&crate::platform::local_agent_setup::platform())
    });
    let suggested = if cursor_supported { "cursor" } else { "codex" };
    // A companion app is here and its CLI is not: setup offers it.
    cx.update(|_, cx| {
        crate::features::local_agents::activation_store(cx).update(cx, |s, cx| {
            s.fixture_companions(vec![(suggested, Presence::Present)]);
            cx.notify();
        })
    });
    launcher.update(cx, |l, cx| {
        let prefs = cx.new(|_| PreferencesStore::memory());
        prefs.update(cx, |p, _| {
            p.state.local_agents.setup_suggestions.enabled = true
        });
        l.set_preference_store(prefs, cx);
        l.show_local(PathBuf::from("/project"), cx)
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    let detected: &[&str] = if cursor_supported {
        &["codex", "hermes", "workbuddy-china"]
    } else {
        &["hermes", "workbuddy-china"]
    };
    for failed in [false, true] {
        launcher.update(cx, |l, cx| {
            l.discovery_override = true;
            l.scanning = false;
            l.set_picker_open(LauncherSlot::Tab(tab), true, cx);
            l.installations = agents::local_agents()
                .iter()
                .filter(|a| detected.contains(&a.id))
                .map(|a| Installation {
                    runtime: a.runtime,
                    id: a.id,
                    label: a.label.into(),
                    executable: PathBuf::from(format!("/fixture/{}", a.id)),
                    chat: true,
                })
                .chain([Installation {
                    runtime: crate::agent::connections::legacy_runtime_registry::Runtime::PUPPYONE,
                    id: agents::BUILT_IN_AGENT_ID,
                    label: agents::BUILT_IN_AGENT_LABEL.into(),
                    executable: PathBuf::new(),
                    chat: true,
                }])
                .collect();
            l.observations = agents::local_agents()
                .iter()
                .map(|a| Observation {
                    id: a.id.into(),
                    status: if detected.contains(&a.id) {
                        ObservationStatus::Found
                    } else if failed && a.id == "claude" {
                        ObservationStatus::Failed
                    } else {
                        ObservationStatus::NotFound
                    },
                    failure: (failed && a.id == "claude").then_some(ObservationFailure::Product),
                })
                .collect();
            cx.notify();
        });
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
        let top = |cx: &mut VisualTestContext, selector: &str| {
            let selector: &'static str = Box::leak(selector.to_owned().into_boxed_str());
            cx.debug_bounds(selector).map(|b| b.top())
        };
        let mut picker_order: Vec<_> = detected
            .iter()
            .map(|id| top(cx, &format!("launcher-agent-{id}")).expect(id))
            .collect();
        picker_order.push(top(cx, "launcher-agent-puppyone-agent").expect("built-in"));
        assert!(
            picker_order.windows(2).all(|w| w[0] < w[1]),
            "{picker_order:?}"
        );
        assert!(top(cx, "launcher-setup").is_some());
        assert!(top(cx, "launcher-shell").is_some());
        for absent in ["claude", "cursor", "opencode", "pi"] {
            assert_eq!(
                top(cx, &format!("launcher-agent-{absent}")),
                None,
                "{absent}"
            );
        }
        assert_eq!(top(cx, "launcher-discovery"), None);
    }
}

/// `resolves Pi AgentBench chrome through the same brand registry as Local
/// Agents settings`, `presents Codex Agent Chat with the ChatGPT mark while
/// retaining its name`: every local Agent's row draws the brand its runtime
/// names in the one catalog Settings also draws from, from an asset that
/// exists; Codex keeps its name and draws the ChatGPT mark.
#[test]
fn every_agent_row_draws_its_brand_from_the_one_catalog() {
    use crate::ui::agent_brand_mark::{AgentMark, LauncherIdentity, svg_path};
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    for product in agents::local_agents() {
        let icon_key = product.runtime.icon_key();
        let identity = LauncherIdentity::brand(&icon_key);
        assert!(
            matches!(identity, LauncherIdentity::Brand(_)),
            "{}",
            product.id
        );
    }
    let pi_mark = AgentMark::from_icon_key("pi").unwrap();
    assert_eq!(
        LauncherIdentity::brand("pi"),
        LauncherIdentity::Brand(pi_mark.clone())
    );
    for dark in [false, true] {
        let mark = svg_path(pi_mark.clone(), dark).unwrap();
        assert!(assets.join(&mark).exists(), "{mark}");
    }
    let codex = agents::local_agents()
        .iter()
        .find(|a| a.id == "codex")
        .unwrap();
    assert_eq!(codex.label, "Codex");
    let codex_mark = AgentMark::from_icon_key("codex").unwrap();
    let mark = svg_path(codex_mark, false).unwrap();
    assert_eq!(mark, "agents/chatgpt-mark.svg");
    assert!(assets.join(&mark).exists());
    let puppy_icon =
        crate::agent::connections::legacy_runtime_registry::Runtime::PUPPYONE.icon_key();
    let puppy_mark = AgentMark::from_icon_key(&puppy_icon).unwrap();
    assert_eq!(
        LauncherIdentity::brand(&puppy_icon),
        LauncherIdentity::Brand(puppy_mark)
    );
}

/// `mounts the contribution-owned history browser only after explicit
/// navigation`: a launcher has no History browser until its History control
/// is clicked; then the browser fills that launcher tab, and Back returns
/// to the launcher.
#[gpui::test]
fn the_history_browser_opens_only_when_asked_and_back_returns_to_the_launcher(
    cx: &mut TestAppContext,
) {
    let (workbench, launcher, cx) = compose(cx);
    let root = tempfile::tempdir().unwrap();
    launcher.update(cx, |l, cx| {
        let prefs = cx.new(|_| PreferencesStore::memory());
        l.set_preference_store(prefs, cx);
        l.show_local(root.path().to_path_buf(), cx);
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    let draw = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
    };
    draw(cx);
    assert!(launcher.read_with(cx, |l, _| l.history.is_empty()));
    assert!(cx.debug_bounds("history-permission-allow").is_none());
    let title = |cx: &mut VisualTestContext| cx.update(|_, cx| launcher.launcher_title(tab, cx));
    let marked = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| launcher.launcher_mark(tab, gpui::rgb(0), cx).is_some())
    };
    assert_eq!((title(cx), marked(cx)), (None, false));
    let open = cx.debug_bounds("launcher-history").unwrap().center();
    cx.simulate_click(open, Modifiers::none());
    draw(cx);
    let browser = launcher.read_with(cx, |l, _| l.history.get(&tab).cloned());
    assert!(cx.debug_bounds("history-permission-allow").is_some());
    assert!(cx.debug_bounds("launcher-shell").is_none());
    // The tab is titled and marked as History while it shows it.
    assert_eq!(title(cx).as_deref(), Some("Chat history"));
    assert!(marked(cx));
    assert!(workbench.read_with(cx, |w, _| w.is_launcher(root.path(), tab)));
    browser
        .expect("the browser fills the launcher tab")
        .update(cx, |_, cx| cx.emit(HistoryBrowserEvent::Back));
    draw(cx);
    assert!(launcher.read_with(cx, |l, _| l.history.is_empty()));
    assert!(cx.debug_bounds("launcher-shell").is_some());
    assert_eq!((title(cx), marked(cx)), (None, false));
}

/// `intersects discovered Agents with the Active Chat visibility settings`:
/// an Agent hidden in Settings has no launcher row even when detected; the
/// Built-in Agent is never hidden.
#[gpui::test]
fn hidden_agents_have_no_row_even_when_detected(cx: &mut TestAppContext) {
    use crate::agent::connections::legacy_runtime_registry::Runtime;
    let (workbench, launcher, cx) = compose(cx);
    launcher.update(cx, |l, cx| l.show_local(PathBuf::from("/project"), cx));
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    let installation = |runtime, id, label: &str| Installation {
        runtime,
        id,
        label: label.into(),
        executable: PathBuf::from(format!("/fixture/{id}")),
        chat: true,
    };
    let rows = |cx: &mut VisualTestContext| {
        open_agent_list(cx);
        [
            "launcher-agent-claude",
            "launcher-agent-codex",
            "launcher-agent-puppyone-agent",
        ]
        .map(|selector| cx.debug_bounds(selector).is_some())
    };
    launcher.update(cx, |l, cx| {
        l.discovery_override = true;
        l.scanning = false;
        l.set_picker_open(LauncherSlot::Tab(tab), true, cx);
        l.installations = vec![
            installation(Runtime::from_static("claude"), "claude", "Claude Code"),
            installation(Runtime::from_static("codex"), "codex", "Codex"),
            installation(
                Runtime::PUPPYONE,
                agents::BUILT_IN_AGENT_ID,
                agents::BUILT_IN_AGENT_LABEL,
            ),
        ];
        cx.notify();
    });
    assert_eq!(rows(cx), [true, true, true]);
    launcher.update(cx, |l, cx| {
        l.set_preferences(
            vec!["claude".into(), agents::BUILT_IN_AGENT_ID.into()],
            AgentRoutingPreferences::default(),
            false,
            cx,
        );
        cx.notify();
    });
    assert_eq!(rows(cx), [false, true, true]);
}

/// Lays out the open session menu, whose Agent rail is always in view.
fn open_agent_list(cx: &mut VisualTestContext) {
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
}

/// What the window's keyboard focus is, by its accessible name.
fn focused_label(cx: &mut VisualTestContext) -> Option<String> {
    use gpui_kit::test::TestQueryExt as _;
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window
            .elements()
            .into_iter()
            .filter(|e| e.focused() == Some(true))
            .min_by_key(|e| std::cmp::Reverse(e.path().len()))
            .and_then(|e| e.label().map(str::to_owned))
    })
}

/// `returns setup focus to the launcher with installed=false|true`: when
/// setup's activation dialog closes with the keyboard in it, the keyboard
/// goes to the launcher's first usable detected Agent, else its bundled
/// one, else its heading — which is focusable but never a Tab stop.
#[gpui::test]
fn closing_setup_gives_the_keyboard_back_to_the_launcher(cx: &mut TestAppContext) {
    use crate::agent::connections::legacy_runtime_registry::Runtime;
    use crate::platform::local_agent_setup::companion::Presence;
    use crate::platform::local_agent_setup::{Observation, ObservationStatus};
    let (workbench, launcher, cx) = compose(cx);
    cx.update(|window, _| window.activate_window());
    let cursor_supported = crate::platform::local_agent_setup::route("cursor").is_some_and(|r| {
        r.platforms
            .contains(&crate::platform::local_agent_setup::platform())
    });
    let suggested = if cursor_supported { "cursor" } else { "codex" };
    cx.update(|_, cx| {
        crate::features::local_agents::activation_store(cx).update(cx, |s, cx| {
            s.fixture_companions(vec![(suggested, Presence::Present)]);
            cx.notify();
        })
    });
    launcher.update(cx, |l, cx| {
        let prefs = cx.new(|_| PreferencesStore::memory());
        prefs.update(cx, |p, _| {
            p.state.local_agents.setup_suggestions.enabled = true
        });
        l.set_preference_store(prefs, cx);
        l.show_local(PathBuf::from("/project"), cx)
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    let hermes = agents::local_agents()
        .iter()
        .find(|a| a.id == "hermes")
        .unwrap();
    let built_in = Installation {
        runtime: Runtime::PUPPYONE,
        id: agents::BUILT_IN_AGENT_ID,
        label: agents::BUILT_IN_AGENT_LABEL.into(),
        executable: PathBuf::new(),
        chat: true,
    };
    let heading = crate::localization::t("puppytwo.launcher.titleLocal").to_string();
    for (installed, bundled, expect_input) in [
        (true, true, true),
        (false, true, true),
        (false, false, false),
    ] {
        launcher.update(cx, |l, cx| {
            l.discovery_override = true;
            l.scanning = false;
            l.installations = installed
                .then(|| Installation {
                    runtime: hermes.runtime,
                    id: hermes.id,
                    label: hermes.label.into(),
                    executable: PathBuf::from("/fixture/hermes"),
                    chat: true,
                })
                .into_iter()
                .chain(bundled.then(|| built_in.clone()))
                .collect();
            l.observations = agents::local_agents()
                .iter()
                .map(|a| Observation {
                    id: a.id.into(),
                    status: if installed && a.id == "hermes" {
                        ObservationStatus::Found
                    } else {
                        ObservationStatus::NotFound
                    },
                    failure: None,
                })
                .collect();
            cx.notify();
        });
        cx.update(|window, cx| {
            window.blur(cx);
            window.draw(cx).clear(cx);
        });
        let activate: &'static str =
            Box::leak(format!("agent-setup-activate:{suggested}").into_boxed_str());
        let open = cx.debug_bounds(activate).expect("setup offers an Agent");
        cx.simulate_click(open.center(), Modifiers::none());
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        assert!(
            cx.update(|window, cx| window.focused(cx).is_some()),
            "the dialog has the keyboard"
        );
        let cancel = cx.debug_bounds("activation-cancel").expect("the dialog");
        cx.simulate_click(cancel.center(), Modifiers::none());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("activation-cancel").is_none(), "closed");
        if expect_input {
            assert!(
                cx.update(|window, cx| {
                    launcher
                        .read(cx)
                        .tab_input(tab)
                        .expect("hero input mounted")
                        .focus_handle(cx)
                        .contains_focused(window, cx)
                }),
                "installed={installed} bundled={bundled}: hero composer should regain focus"
            );
        } else {
            assert_eq!(
                focused_label(cx).as_deref(),
                Some(heading.as_str()),
                "installed={installed} bundled={bundled}"
            );
        }
    }
    // The heading is focusable, never a Tab stop.
    cx.update(|window, cx| {
        window.blur(cx);
        for _ in 0..12 {
            window.focus_next(cx);
            window.draw(cx).clear(cx);
        }
    });
    let mut stops = vec![];
    for _ in 0..12 {
        cx.update(|window, cx| window.focus_next(cx));
        stops.extend(focused_label(cx));
    }
    assert!(!stops.is_empty() && !stops.contains(&heading), "{stops:?}");
}

/// `delays compact feedback outside the Agent list, adds results
/// immediately, and preserves keyed focus`: the launcher's status says
/// nothing for discovery's first 200ms, then what it is doing, and that the
/// scan is complete once it finds an Agent; the status and the feedback
/// row sit outside the detected Agents' list; a found Agent shows at once,
/// and the row the keyboard is on keeps it while discovery adds an Agent
/// before it. A failed or empty scan announces nothing.
#[gpui::test]
fn discovery_keeps_a_focused_row_and_announces_when_the_scan_is_done(cx: &mut TestAppContext) {
    use crate::agent::connections::legacy_runtime_registry::Runtime;
    use crate::platform::local_agent_setup::{Observation, ObservationFailure, ObservationStatus};
    use gpui_kit::test::TestQueryExt as _;
    use std::time::{Duration, Instant};
    let (workbench, launcher, cx) = compose(cx);
    cx.update(|window, _| window.activate_window());
    launcher.update(cx, |l, cx| l.show_local(PathBuf::from("/project"), cx));
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    let slot = LauncherSlot::Tab(tab);
    let installation = |runtime, id, label: &str| Installation {
        runtime,
        id,
        label: label.into(),
        executable: PathBuf::from(format!("/fixture/{id}")),
        chat: true,
    };
    let claude = installation(Runtime::from_static("claude"), "claude", "Claude Code");
    let codex = installation(Runtime::from_static("codex"), "codex", "Codex");
    let bundled = installation(
        Runtime::PUPPYONE,
        agents::BUILT_IN_AGENT_ID,
        agents::BUILT_IN_AGENT_LABEL,
    );
    let set =
        |cx: &mut VisualTestContext,
         f: &dyn Fn(&mut AgentBenchLauncher, &mut Context<AgentBenchLauncher>)| {
            launcher.update(cx, |l, cx| {
                l.discovery_override = true;
                f(l, cx);
                cx.notify();
            });
            cx.update(|w, cx| {
                w.draw(cx).clear(cx);
            });
        };
    // The launcher's status, and whether it sits in the Agent list.
    let status = |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            let found = window.find_all_by_role(Role::Status);
            assert_eq!(found.len(), 1, "one status");
            let list = ElementId::from(SharedString::from("launcher-agents"));
            assert!(!found[0].path().contains(&list), "outside the Agent list");
            found[0]
                .label()
                .map(str::to_owned)
                .filter(|l| !l.is_empty())
        })
    };
    let in_list = |cx: &mut VisualTestContext, label: &str| {
        cx.update(|window, _| {
            let list = ElementId::from(SharedString::from("launcher-agents"));
            window.find_by_label(label).path().contains(&list)
        })
    };
    let say = |key: &str| Some(crate::localization::t(key).to_string());
    set(cx, &|l, cx| {
        l.installations = vec![bundled.clone()];
        l.observations = vec![];
        l.scanning = true;
        l.refreshing = false;
        l.set_picker_open(slot, true, cx);
        l.scan_started = Some(Instant::now());
    });
    assert_eq!(status(cx), None, "nothing for the first 200ms");
    set(cx, &|l, _| {
        l.scan_started = Some(Instant::now() - Duration::from_millis(200));
    });
    assert_eq!(status(cx), say("terminal.launcher.detecting"));
    // The open menu says it waits, outside the Agents rail; the composer's
    // trigger never spins.
    assert!(cx.debug_bounds("launcher-agents").is_some());
    assert!(cx.debug_bounds("launcher-models-loading").is_some());
    assert!(cx.debug_bounds("launcher-discovery").is_none());
    set(cx, &|l, _| {
        l.installations = vec![codex.clone(), bundled.clone()]
    });
    assert!(in_list(cx, "Codex"), "found at once, in the Agent rail");
    // The keyboard moves onto Codex.
    cx.update(|window, cx| window.blur(cx));
    let mut reached = false;
    for _ in 0..24 {
        cx.update(|window, cx| window.focus_next(cx));
        if focused_label(cx).as_deref() == Some("Codex") {
            reached = true;
            break;
        }
    }
    assert!(reached, "Codex is a Tab stop");
    let announced = status(cx);
    set(cx, &|l, _| {
        l.installations = vec![claude.clone(), codex.clone(), bundled.clone()]
    });
    assert_eq!(focused_label(cx).as_deref(), Some("Codex"), "keyed focus");
    assert_eq!(status(cx), announced, "adding a row says nothing new");
    cx.update(|window, cx| window.focus_prev(cx));
    assert_eq!(focused_label(cx).as_deref(), Some("Claude Code"));
    cx.update(|window, cx| window.focus_next(cx));
    assert_eq!(focused_label(cx).as_deref(), Some("Codex"));
    set(cx, &|l, _| l.scanning = false);
    assert_eq!(focused_label(cx).as_deref(), Some("Codex"));
    assert_eq!(cx.debug_bounds("launcher-discovery"), None);
    assert_eq!(status(cx), say("terminal.launcher.detectionComplete"));
    // A failed scan, or one that found nothing, announces nothing.
    set(cx, &|l, _| {
        l.observations = vec![Observation {
            id: "claude".into(),
            status: ObservationStatus::Failed,
            failure: Some(ObservationFailure::Product),
        }]
    });
    assert_eq!(status(cx), None);
    set(cx, &|l, _| {
        l.observations = vec![Observation {
            id: "claude".into(),
            status: ObservationStatus::Unknown,
            failure: Some(ObservationFailure::EnvironmentUnavailable),
        }]
    });
    assert_eq!(status(cx), None);
    set(cx, &|l, _| {
        l.observations = vec![];
        l.installations = vec![bundled.clone()];
    });
    assert_eq!(status(cx), None);
}

#[gpui::test]
fn l1_composer_selects_agent_from_popover_and_focuses_prompt(cx: &mut TestAppContext) {
    use crate::agent::connections::legacy_runtime_registry::Runtime;
    crate::localization::set_current("en");
    let (workbench, launcher, cx) = compose(cx);
    cx.update(|window, _| window.activate_window());
    launcher.update(cx, |l, cx| {
        l.show_local(PathBuf::from("/project"), cx);
        l.discovery_override = true;
        l.scanning = false;
        l.installations = vec![
            Installation {
                runtime: Runtime::from_static("claude"),
                id: "claude",
                label: "Claude Code".into(),
                executable: PathBuf::from("/fixture/claude"),
                chat: true,
            },
            Installation {
                runtime: Runtime::from_static("codex"),
                id: "codex",
                label: "Codex".into(),
                executable: PathBuf::from("/fixture/codex"),
                chat: true,
            },
        ];
        cx.notify();
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    cx.update(|w, cx| w.draw(cx).clear(cx));

    // Default active agent is the first detected local agent.
    assert_eq!(
        launcher.read_with(cx, |l, _| l.active_installation().map(|i| i.id)),
        Some("claude")
    );
    // The first screen is a title saying where the Agent works above the
    // prompt, the two together at the page's vertical centre.
    let heading_bounds = cx
        .debug_bounds("launcher-heading")
        .expect("the title renders");
    let composer_bounds = cx
        .debug_bounds("launcher-composer-input")
        .expect("hero composer input renders");
    assert!(heading_bounds.size.height > px(1.));
    assert!(heading_bounds.bottom() <= composer_bounds.origin.y);
    let page = cx.debug_bounds("launcher-page").expect("launcher page");
    let stage = cx.debug_bounds("launcher-stage").expect("launcher stage");
    assert!(
        (stage.center().y - page.center().y).abs() <= px(1.),
        "the prompt is vertically centred: stage {:?} in page {:?}",
        stage,
        page
    );
    assert!(cx.debug_bounds("launcher-brand-logo").is_none());
    assert!(cx.debug_bounds("launcher-subtitle").is_none());
    // The session trigger sits right beside send, at the row's right end.
    let picker = cx
        .debug_bounds("launcher-agent-picker")
        .expect("session trigger renders");
    let send = cx.debug_bounds("launcher-send").expect("send renders");
    assert!(
        picker.right() <= send.origin.x && send.origin.x - picker.right() <= px(4.),
        "the session trigger hugs send: picker {picker:?}, send {send:?}"
    );
    assert!(cx.debug_bounds("launcher-send").is_some());
    assert!(cx.debug_bounds("launcher-agent-codex").is_none());

    // Clicking the Agent pill opens the session menu; its rail of Agent
    // marks heads it on the left, the models to its right, and picking Codex
    // switches.
    let pill = cx.debug_bounds("launcher-agent-picker").unwrap().center();
    cx.simulate_click(pill, Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));
    open_agent_list(cx);
    let codex = cx
        .debug_bounds("launcher-agent-codex")
        .expect("Codex appears in the Agent rail");
    let claude = cx
        .debug_bounds("launcher-agent-claude")
        .expect("Claude Code appears in the Agent rail");
    assert_eq!(
        codex.origin.x, claude.origin.x,
        "the Agents form one column"
    );
    let model = cx
        .debug_bounds("launcher-model-default")
        .or_else(|| cx.debug_bounds("launcher-model-0"))
        .expect("the models column");
    assert!(
        model.origin.x > codex.right(),
        "models sit right of the rail"
    );
    let codex_row = codex.center();
    cx.simulate_click(codex_row, Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));

    assert_eq!(
        launcher.read_with(cx, |l, _| l.active_installation().map(|i| i.id)),
        Some("codex")
    );
    // Switching keeps the menu open so the new Agent's models and reasoning
    // can be chosen next.
    assert!(
        cx.debug_bounds("launcher-agent-popover").is_some(),
        "the menu stays open for model / reasoning after switching Agent"
    );
    // Clicking the trigger pill again closes the popover cleanly.
    let pill = cx.debug_bounds("launcher-agent-picker").unwrap().center();
    cx.simulate_click(pill, Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("launcher-agent-popover").is_none(),
        "clicking trigger pill closes popover"
    );

    // Placeholder text matches the newly selected Agent and aligns vertically
    // with the actual editable text line / caret (not offset by items_center).
    let placeholder_text = launcher.read_with(cx, |l, cx| {
        l.tab_input(tab)
            .expect("hero input mounted")
            .read(cx)
            .placeholder()
            .to_owned()
    });
    assert!(
        placeholder_text.contains("Codex"),
        "placeholder should update to match Codex: {placeholder_text:?}"
    );
    let placeholder_bounds = cx
        .debug_bounds("form-input-placeholder")
        .expect("placeholder overlay renders");
    let input_bounds = cx
        .debug_bounds("launcher-composer-input")
        .expect("hero input container");
    // Textarea top edge sits inside the 12px top padding, aligned with placeholder top.
    assert!(
        (placeholder_bounds.origin.y - (input_bounds.origin.y + px(12.))).abs() <= px(1.5),
        "placeholder top aligns with input top inset: placeholder={placeholder_bounds:?} input={input_bounds:?}"
    );
    let caret = launcher
        .read_with(cx, |l, cx| {
            l.tab_input(tab)
                .expect("hero input mounted")
                .read(cx)
                .cursor_bounds(cx)
        })
        .expect("focused hero input paints a caret");
    assert!(
        (caret.origin.y - placeholder_bounds.origin.y).abs() <= px(4.),
        "caret must sit on the same first line as the placeholder (not vertically centered 10.5px lower): caret={caret:?} placeholder={placeholder_bounds:?}"
    );
}

#[gpui::test]
fn switching_provider_persists_routing_syncs_placeholder_without_render_and_never_reverts_to_codex(
    cx: &mut TestAppContext,
) {
    use crate::agent::connections::legacy_runtime_registry::Runtime;
    crate::localization::set_current("en");
    let (workbench, launcher, cx) = compose(cx);
    cx.update(|window, _| window.activate_window());

    let prefs = cx.update(|_, cx| {
        cx.new(|_| {
            let mut store = PreferencesStore::memory();
            store.state.agent_routing = store.state.agent_routing.select_runtime(Some("codex"));
            store
        })
    });

    let inst = |runtime, id: &'static str, label: &str| Installation {
        runtime,
        id,
        label: label.into(),
        executable: PathBuf::from(format!("/fixture/{id}")),
        chat: true,
    };
    let all = vec![
        inst(Runtime::from_static("claude"), "claude", "Claude Code"),
        inst(Runtime::from_static("codex"), "codex", "Codex"),
        inst(Runtime::from_static("cursor"), "cursor", "Cursor"),
        inst(Runtime::from_static("opencode"), "opencode", "OpenCode"),
        inst(Runtime::from_static("pi"), "pi", "Pi"),
        inst(
            Runtime::from_static("workbuddy"),
            "workbuddy-china",
            "WorkBuddy (China)",
        ),
        inst(
            Runtime::PUPPYONE,
            agents::BUILT_IN_AGENT_ID,
            agents::BUILT_IN_AGENT_LABEL,
        ),
    ];

    launcher.update(cx, |l, cx| {
        l.set_preference_store(prefs.clone(), cx);
        l.show_local(PathBuf::from("/project"), cx);
        l.discovery_override = true;
        // Simulate partial discovery where Claude arrived before Codex.
        l.scanning = true;
        l.installations = vec![all[0].clone(), all[6].clone()];
        l.sync_placeholders(cx);
        cx.notify();
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    cx.update(|w, cx| w.draw(cx).clear(cx));

    // Must hold remembered Codex steady while scanning instead of flashing Claude.
    assert_eq!(
        launcher.read_with(cx, |l, _| l.active_installation().map(|i| i.id)),
        Some("codex")
    );

    // Discovery finishes with all providers.
    launcher.update(cx, |l, cx| {
        l.scanning = false;
        l.installations = all.clone();
        l.sync_placeholders(cx);
        cx.notify();
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));

    // Switch through every provider via the popover and verify:
    // 1. active_installation updates immediately
    // 2. PreferencesStore.agent_routing.selected_runtime_id persists canonical id
    // 3. hero input placeholder updates immediately (before any subsequent render!)
    // 4. clicking the pill again while open closes cleanly without reopening
    // 5. subsequent preference / discovery notifications never revert to Codex
    // Open the unified popover once; switching along the provider rail keeps it
    // open so users can inspect each provider's models & reasoning live.
    let pill = cx.debug_bounds("launcher-agent-picker").unwrap().center();
    cx.simulate_click(pill, Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));

    for (id, expected_runtime, expected_label) in [
        ("claude", "claude", "Claude Code"),
        ("cursor", "cursor", "Cursor"),
        ("opencode", "opencode-native", "OpenCode"),
        ("pi", "pi", "Pi"),
        ("workbuddy-china", "workbuddy-china", "WorkBuddy (China)"),
        ("puppyone-agent", "puppyone-agent", "Built-in Agent"),
    ] {
        let selector: &'static str = Box::leak(format!("launcher-agent-{id}").into_boxed_str());
        open_agent_list(cx);
        let row = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} must appear in popover"))
            .center();
        cx.simulate_click(row, Modifiers::none());

        // Verify BEFORE the next draw: state, preferences, and placeholder all updated eagerly.
        assert_eq!(
            launcher.read_with(cx, |l, _| l.active_installation().map(|i| i.id)),
            Some(id)
        );
        assert_eq!(
            prefs.read_with(cx, |p, _| p.state.agent_routing.selected_runtime_id.clone()),
            Some(expected_runtime.to_string())
        );
        let placeholder = launcher.read_with(cx, |l, cx| {
            l.tab_input(tab)
                .expect("hero input mounted")
                .read(cx)
                .placeholder()
                .to_owned()
        });
        assert!(
            placeholder.contains(expected_label),
            "placeholder must match {expected_label} immediately after switch, got {placeholder:?}"
        );

        // Simulate preference echo & inventory update: must NEVER jump back to Codex.
        let routing = prefs.read_with(cx, |p, _| p.state.agent_routing.clone());
        launcher.update(cx, |l, cx| {
            l.set_preferences(vec![], routing, false, cx);
            l.sync_placeholders(cx);
        });
        cx.update(|w, cx| w.draw(cx).clear(cx));
        assert_eq!(
            launcher.read_with(cx, |l, _| l.active_installation().map(|i| i.id)),
            Some(id),
            "provider must stay on {id} after preference/discovery sync"
        );
    }

    // Trigger toggle: already open -> click closes cleanly, then open + close again.
    let pill = cx.debug_bounds("launcher-agent-picker").unwrap().center();
    cx.simulate_click(pill, Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("launcher-agent-popover").is_none(),
        "clicking the trigger while open must close the popover"
    );
    let pill = cx.debug_bounds("launcher-agent-picker").unwrap().center();
    cx.simulate_click(pill, Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));
    assert!(cx.debug_bounds("launcher-agent-popover").is_some());
    let pill = cx.debug_bounds("launcher-agent-picker").unwrap().center();
    cx.simulate_click(pill, Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("launcher-agent-popover").is_none(),
        "clicking the trigger while open must close the popover"
    );
}

#[gpui::test]
fn two_launcher_tabs_keep_independent_drafts_and_closing_destroys_state(cx: &mut TestAppContext) {
    let (workbench, launcher, cx) = compose(cx);
    launcher.update(cx, |l, cx| l.show_local(PathBuf::from("/project"), cx));

    let tab_a = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    cx.update(|w, cx| w.draw(cx).clear(cx));
    let input_a = launcher
        .read_with(cx, |l, _| l.tab_input(tab_a))
        .expect("tab A mounts its own hero input");
    input_a.update(cx, |i, cx| i.set_text("draft for tab A", cx));

    let tab_b = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    cx.update(|w, cx| w.draw(cx).clear(cx));
    let input_b = launcher
        .read_with(cx, |l, _| l.tab_input(tab_b))
        .expect("tab B mounts its own hero input");

    // 1 tab = 1 page: each launcher tab owns its own TextInput and draft.
    assert_ne!(input_a.entity_id(), input_b.entity_id());
    assert_eq!(input_b.read_with(cx, |i, cx| i.current_text(cx)), "");
    input_b.update(cx, |i, cx| i.set_text("draft for tab B", cx));
    assert_eq!(
        input_a.read_with(cx, |i, cx| i.current_text(cx)),
        "draft for tab A"
    );

    // Closing tab B destroys tab B's launcher page state while tab A stays intact.
    workbench.update(cx, |w, cx| w.close_for_test(tab_b, cx));
    cx.run_until_parked();
    cx.update(|w, cx| w.draw(cx).clear(cx));
    assert!(!launcher.read_with(cx, |l, _| l.has_tab_page(tab_b)));
    assert!(launcher.read_with(cx, |l, _| l.has_tab_page(tab_a)));
    assert_eq!(
        launcher
            .read_with(cx, |l, _| l.tab_input(tab_a))
            .expect("tab A survives")
            .read_with(cx, |i, cx| i.current_text(cx)),
        "draft for tab A"
    );

    // Closing the final tab destroys its page state and renders zero ghost launcher.
    workbench.update(cx, |w, cx| w.close_for_test(tab_a, cx));
    cx.run_until_parked();
    cx.update(|w, cx| w.draw(cx).clear(cx));
    assert!(!launcher.read_with(cx, |l, _| l.has_tab_page(tab_a)));
    assert!(cx.debug_bounds("launcher-heading").is_none());
    assert!(cx.debug_bounds("launcher-composer-input").is_none());
}

#[gpui::test]
fn dropping_explorer_files_stages_mentions_and_images_and_refuses_other_workspaces(
    cx: &mut TestAppContext,
) {
    use crate::agent::connections::legacy_runtime_registry::Runtime;
    use crate::features::chat_session::{SeededAttachment, SeededPromptSegment};
    use crate::ui::resource_drag::ResourceDrag;

    crate::localization::set_current("en");
    let ours = tempfile::tempdir().unwrap();
    let theirs = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(ours.path().join("docs")).unwrap();
    std::fs::write(ours.path().join("AGENTS.md"), "# Agents\n").unwrap();
    std::fs::write(ours.path().join("docs/guide.md"), "# Guide\n").unwrap();
    std::fs::write(ours.path().join("capture.png"), b"png").unwrap();
    std::fs::write(theirs.path().join("secret.md"), "# Secret\n").unwrap();

    let (workbench, launcher, cx) = compose(cx);
    cx.update(|window, _| window.activate_window());
    launcher.update(cx, |l, cx| {
        l.show_local(ours.path().to_path_buf(), cx);
        l.discovery_override = true;
        l.scanning = false;
        l.installations = vec![
            Installation {
                runtime: Runtime::from_static("claude"),
                id: "claude",
                label: "Claude Code".into(),
                executable: PathBuf::from("/fixture/claude"),
                chat: true,
            },
            Installation {
                runtime: Runtime::from_static("codex"),
                id: "codex",
                label: "Codex".into(),
                executable: PathBuf::from("/fixture/codex"),
                chat: true,
            },
        ];
        cx.notify();
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    let slot = LauncherSlot::Tab(tab);
    cx.update(|w, cx| w.draw(cx).clear(cx));

    // Local mode exposes the leading `+` (files from this computer).
    assert!(cx.debug_bounds("launcher-attach-trigger").is_some());

    // 1. Cross-workspace drag is refused with the localized notice.
    let other_ws = crate::workspace::Workspace::open(theirs.path()).unwrap();
    let cross_drag = ResourceDrag {
        single_file: true,
        paths: vec![PathBuf::from("secret.md")],
        label: "secret.md".into(),
        workspace: Some(other_ws),
        native: Rc::new(std::cell::Cell::new(false)),
    };
    launcher.update_in(cx, |l, w, cx| {
        l.drop_resources(slot, 0, Some(tab), &cross_drag, w, cx);
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));
    assert!(launcher.read_with(cx, |l, _| l.staged_attachments(tab).is_empty()));
    assert!(
        cx.debug_bounds(
            "launcher-notice:That item belongs to another workspace and was not added."
        )
        .is_some()
    );

    // 2. Non-local/Cloud workspace drag is refused with resourceUnavailable.
    let cloud_ws = crate::workspace::Workspace::from_provider(Arc::new(
        crate::workspace::testing::Memory::new("memory://cloud/project/"),
    ))
    .unwrap();
    let cloud_drag = ResourceDrag {
        single_file: true,
        paths: vec![PathBuf::from("doc.md")],
        label: "doc.md".into(),
        workspace: Some(cloud_ws),
        native: Rc::new(std::cell::Cell::new(false)),
    };
    launcher.update_in(cx, |l, w, cx| {
        l.drop_resources(slot, 0, Some(tab), &cloud_drag, w, cx);
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));
    assert!(launcher.read_with(cx, |l, _| l.staged_attachments(tab).is_empty()));
    assert!(
        cx.debug_bounds("launcher-notice:That workspace item is no longer available.")
            .is_some()
    );

    // 3. Same-workspace drag stages text files as atomic inline `@path` chips
    //    and images on the 40px visual shelf.
    let own_ws = crate::workspace::Workspace::open(ours.path()).unwrap();
    let own_drag = ResourceDrag {
        single_file: false,
        paths: vec![
            PathBuf::from("AGENTS.md"),
            PathBuf::from("docs/guide.md"),
            PathBuf::from("capture.png"),
        ],
        label: "3 items".into(),
        workspace: Some(own_ws),
        native: Rc::new(std::cell::Cell::new(false)),
    };
    launcher.update_in(cx, |l, w, cx| {
        l.drop_resources(slot, 0, Some(tab), &own_drag, w, cx);
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));

    assert_eq!(
        launcher.read_with(cx, |l, _| l.staged_attachments(tab)),
        vec![
            ("AGENTS.md".to_owned(), false),
            ("guide.md".to_owned(), false),
            ("capture.png".to_owned(), true),
        ]
    );
    assert!(cx.debug_bounds("agent-mention:@AGENTS.md").is_some());
    assert!(cx.debug_bounds("agent-mention:@docs/guide.md").is_some());
    assert!(cx.debug_bounds("launcher-attachment:capture.png").is_some());

    // Seeded submission captures both ordered Mention segments and all 3 attachments.
    let submission = launcher.read_with(cx, |l, cx| l.build_seeded_submission(slot, cx));
    assert_eq!(submission.attachments.len(), 3);
    assert!(matches!(
        &submission.attachments[0],
        SeededAttachment::WorkspacePath { relative_path, .. } if relative_path == "AGENTS.md"
    ));
    assert!(
        submission
            .segments
            .contains(&SeededPromptSegment::Mention(0))
    );
    assert!(
        submission
            .segments
            .contains(&SeededPromptSegment::Mention(1))
    );

    // 4. Switching Agent preserves all staged attachments and inline mentions.
    let pill = cx.debug_bounds("launcher-agent-picker").unwrap().center();
    cx.simulate_click(pill, Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));
    open_agent_list(cx);
    let codex_row = cx.debug_bounds("launcher-agent-codex").unwrap().center();
    cx.simulate_click(codex_row, Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));
    assert_eq!(
        launcher.read_with(cx, |l, _| l.active_installation().map(|i| i.id)),
        Some("codex")
    );
    assert_eq!(
        launcher
            .read_with(cx, |l, _| l.staged_attachments(tab))
            .len(),
        3
    );

    // 5. Hovering the visual image card reveals its remove button; clicking drops only that image.
    let card_center = cx
        .debug_bounds("launcher-attachment:capture.png")
        .unwrap()
        .center();
    cx.simulate_mouse_move(card_center, None, Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));
    let remove_img = cx
        .debug_bounds("launcher-attachment-remove:capture.png")
        .unwrap()
        .center();
    cx.simulate_click(remove_img, Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));
    assert!(cx.debug_bounds("launcher-attachment:capture.png").is_none());
    assert_eq!(
        launcher.read_with(cx, |l, _| l.staged_attachments(tab)),
        vec![
            ("AGENTS.md".to_owned(), false),
            ("guide.md".to_owned(), false),
        ]
    );

    // 6. Deleting an inline `@AGENTS.md` token removes its backing attachment.
    let first_token_id =
        launcher.read_with(cx, |l, cx| l.tab_input(tab).unwrap().read(cx).token_ids(cx))[0].clone();
    let input = launcher.read_with(cx, |l, _| l.tab_input(tab).unwrap());
    input.update_in(cx, |i, w, cx| {
        assert!(i.remove_token(&first_token_id, w, cx));
    });
    launcher.update(cx, |l, cx| l.sync_page_attachments(slot, cx));
    cx.update(|w, cx| w.draw(cx).clear(cx));
    assert_eq!(
        launcher.read_with(cx, |l, _| l.staged_attachments(tab)),
        vec![("guide.md".to_owned(), false)]
    );
    assert!(cx.debug_bounds("agent-mention:@AGENTS.md").is_none());
    assert!(cx.debug_bounds("agent-mention:@docs/guide.md").is_some());
}

#[gpui::test]
fn dropping_external_finder_files_and_pasting_images_work_on_launcher(cx: &mut TestAppContext) {
    use crate::agent::connections::legacy_runtime_registry::Runtime;
    use crate::features::chat_session::SeededAttachment;
    use crate::ui::form_input::PastedFiles;
    use gpui::{ExternalPaths, FileDropEvent, Image, ImageFormat};

    crate::localization::set_current("en");
    let project = tempfile::tempdir().unwrap();
    let finder = tempfile::tempdir().unwrap();
    let inside_file = project.path().join("README.md");
    let ext_note = finder.path().join("notes.txt");
    let ext_img = finder.path().join("diagram.png");
    let ext_dir = finder.path().join("external-dir");
    std::fs::write(&inside_file, "# Readme\n").unwrap();
    std::fs::write(&ext_note, "notes").unwrap();
    std::fs::write(&ext_img, b"png").unwrap();
    std::fs::create_dir_all(&ext_dir).unwrap();

    let (workbench, launcher, cx) = compose(cx);
    cx.update(|window, _| window.activate_window());
    launcher.update(cx, |l, cx| {
        l.show_local(project.path().to_path_buf(), cx);
        l.discovery_override = true;
        l.scanning = false;
        l.installations = vec![Installation {
            runtime: Runtime::from_static("codex"),
            id: "codex",
            label: "Codex".into(),
            executable: PathBuf::from("/fixture/codex"),
            chat: true,
        }];
        cx.notify();
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    let slot = LauncherSlot::Tab(tab);
    cx.update(|w, cx| w.draw(cx).clear(cx));

    // Real GPUI FileDropEvent directly over the Hero Composer input.
    let target = cx
        .debug_bounds("launcher-composer-input")
        .expect("composer input renders")
        .center();
    cx.simulate_event(FileDropEvent::Entered {
        position: target,
        paths: ExternalPaths(
            vec![
                inside_file.clone(),
                ext_note.clone(),
                ext_img.clone(),
                ext_dir.clone(),
            ]
            .into(),
        ),
    });
    cx.simulate_event(FileDropEvent::Submit { position: target });
    cx.run_until_parked();
    cx.update(|w, cx| w.draw(cx).clear(cx));

    assert!(cx.debug_bounds("agent-mention:@README.md").is_some());
    assert!(cx.debug_bounds("agent-mention:@notes.txt").is_some());
    assert!(cx.debug_bounds("launcher-attachment:diagram.png").is_some());
    let prompt_text = launcher.read_with(cx, |l, cx| {
        l.tab_input(tab).unwrap().read(cx).current_text(cx)
    });
    assert!(
        prompt_text.contains(&ext_dir.to_string_lossy().to_string()),
        "dropped external directory path should be inserted into prompt: {prompt_text:?}"
    );

    // Pasting an image via clipboard (`PastedFiles`) stages a visual card.
    let pasted = PastedFiles {
        images: vec![Image::from_bytes(ImageFormat::Png, vec![1, 2, 3, 4])],
        paths: vec![],
    };
    launcher.update_in(cx, |l, w, cx| {
        l.paste_files(slot, 0, Some(tab), &pasted, w, cx);
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("launcher-attachment:pasted-image-1.png")
            .is_some()
    );

    let submission = launcher.read_with(cx, |l, cx| l.build_seeded_submission(slot, cx));
    assert_eq!(submission.attachments.len(), 4);
    assert!(
        matches!(
            &submission.attachments[0],
            SeededAttachment::ExternalFile { display_name, .. } if display_name == "notes.txt"
        ) || matches!(
            &submission.attachments[0],
            SeededAttachment::WorkspacePath { relative_path, .. } if relative_path == "README.md"
        )
    );
    assert!(submission.attachments.iter().any(|a| matches!(
        a,
        SeededAttachment::WorkspacePath { relative_path, .. } if relative_path == "README.md"
    )));
    assert!(submission.attachments.iter().any(|a| matches!(
        a,
        SeededAttachment::ExternalFile { display_name, .. } if display_name == "notes.txt"
    )));
    assert!(submission.attachments.iter().any(|a| matches!(
        a,
        SeededAttachment::ExternalFile { display_name, .. } if display_name == "diagram.png"
    )));
    assert!(submission.attachments.iter().any(|a| matches!(
        a,
        SeededAttachment::PastedImage { name, .. } if name == "pasted-image-1.png"
    )));
}

#[gpui::test]
fn l1_launcher_shows_provider_parameter_pickers_persists_per_provider_routes_and_switches_cleanly(
    cx: &mut TestAppContext,
) {
    use crate::agent::connections::legacy_runtime_registry::Runtime;
    use crate::agent::contract::dto::{Capabilities, Mode, Model, RuntimeInspection};

    crate::localization::set_current("en");
    let (workbench, launcher, cx) = compose(cx);
    cx.update(|window, _| window.activate_window());

    let prefs = cx.update(|_, cx| {
        cx.new(|_| {
            let mut store = PreferencesStore::memory();
            store.state.agent_routing = store.state.agent_routing.select_runtime(Some("codex"));
            store
        })
    });

    let codex_inspection = RuntimeInspection {
        selected_runtime_id: Some("codex".into()),
        capabilities: Some(Capabilities {
            model_selection: true,
            mode_selection: true,
            ..Default::default()
        }),
        models: vec![
            Model {
                id: "gpt-5.4".into(),
                model: "gpt-5.4".into(),
                display_name: "GPT-5.4".into(),
                is_default: true,
                provider_id: Some("openai".into()),
                variants: Some(vec!["low".into(), "medium".into(), "high".into()]),
                default_variant: Some("medium".into()),
                ..Default::default()
            },
            Model {
                id: "o3".into(),
                model: "o3".into(),
                display_name: "o3".into(),
                is_default: false,
                provider_id: Some("openai".into()),
                variants: Some(vec!["medium".into(), "high".into(), "xhigh".into()]),
                default_variant: Some("high".into()),
                ..Default::default()
            },
        ],
        modes: Some(vec![
            Mode {
                id: "agent".into(),
                display_name: "Agent".into(),
                description: String::new(),
                is_default: true,
            },
            Mode {
                id: "plan".into(),
                display_name: "Plan".into(),
                description: String::new(),
                is_default: false,
            },
        ]),
        ..Default::default()
    };
    let cursor_inspection = RuntimeInspection {
        selected_runtime_id: Some("cursor".into()),
        capabilities: Some(Capabilities {
            model_selection: true,
            mode_selection: true,
            ..Default::default()
        }),
        models: vec![
            Model {
                id: "auto".into(),
                model: "auto".into(),
                display_name: "Auto".into(),
                is_default: true,
                ..Default::default()
            },
            Model {
                id: "composer".into(),
                model: "composer".into(),
                display_name: "Composer".into(),
                is_default: false,
                ..Default::default()
            },
        ],
        modes: Some(vec![
            Mode {
                id: "agent".into(),
                display_name: "Agent".into(),
                description: String::new(),
                is_default: true,
            },
            Mode {
                id: "ask".into(),
                display_name: "Ask".into(),
                description: String::new(),
                is_default: false,
            },
        ]),
        ..Default::default()
    };

    launcher.update(cx, |l, cx| {
        l.discovery_override = true;
        l.scanning = false;
        l.installations = vec![
            Installation {
                runtime: Runtime::from_static("codex"),
                id: "codex",
                label: "Codex".into(),
                executable: PathBuf::from("/fixture/codex"),
                chat: true,
            },
            Installation {
                runtime: Runtime::from_static("cursor"),
                id: "cursor",
                label: "Cursor".into(),
                executable: PathBuf::from("/fixture/cursor"),
                chat: true,
            },
        ];
        l.inspection_override
            .insert("codex".into(), codex_inspection);
        l.inspection_override
            .insert("cursor".into(), cursor_inspection);
        l.set_preference_store(prefs.clone(), cx);
        l.show_local(PathBuf::from("/project"), cx);
        cx.notify();
    });
    workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    let draw = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|w, cx| w.draw(cx).clear(cx));
    };
    let click = |cx: &mut VisualTestContext, selector: &'static str| {
        let bounds = cx.debug_bounds(selector).expect(selector);
        cx.simulate_click(bounds.center(), Modifiers::none());
        draw(cx);
    };
    draw(cx);

    // 1. No dangling controls below the composer; the session menu lists
    // flat models with the reasoning bar at its foot, no Mode row and no
    // caption naming the Agent.
    assert!(cx.debug_bounds("launcher-controls").is_none());
    click(cx, "launcher-agent-picker");
    assert!(cx.debug_bounds("launcher-agent-popover").is_some());
    assert!(cx.debug_bounds("launcher-model-0").is_some());
    assert!(cx.debug_bounds("launcher-model-1").is_some());
    assert!(cx.debug_bounds("launcher-reasoning-footer").is_some());
    assert!(cx.debug_bounds("launcher-effort-0").is_some());
    assert!(cx.debug_bounds("launcher-mode").is_none());
    // The card is one height whatever is chosen inside it, so the rail's marks
    // stay under the pointer: the rail spans the card, and it is checked again
    // after every choice below.
    let rail_at_rest = cx.debug_bounds("launcher-agents").expect("the rail");
    let cursor_mark = cx
        .debug_bounds("launcher-agent-cursor")
        .expect("Cursor's mark");
    let card_holds = |cx: &mut VisualTestContext, when: &str| {
        assert_eq!(
            cx.debug_bounds("launcher-agents"),
            Some(rail_at_rest),
            "the card keeps its height {when}"
        );
        assert_eq!(
            cx.debug_bounds("launcher-agent-cursor"),
            Some(cursor_mark),
            "the marks stay put {when}"
        );
    };

    // 2. Clicking o3 (index 1) selects o3 while keeping the popover open so
    // its reasoning bar updates in place below the model list. Clicking the
    // Extra high segment (index 2 of medium, high, xhigh) persists under
    // routes["codex"]; the provider's own word sits over the bar, and there is
    // no reset button.
    click(cx, "launcher-model-1");
    assert!(cx.debug_bounds("launcher-agent-popover").is_some());
    let model = cx.debug_bounds("launcher-model-1").expect("o3's row");
    let effort = cx
        .debug_bounds("launcher-effort-2")
        .expect("o3's xhigh segment");
    assert!(
        effort.origin.y >= model.bottom(),
        "reasoning bar below the model list"
    );
    click(cx, "launcher-effort-2");
    assert!(cx.debug_bounds("launcher-agent-popover").is_some());
    assert!(cx.debug_bounds("launcher-reasoning-reset").is_none());
    card_holds(cx, "after choosing a model and its reasoning");
    let name = cx
        .debug_bounds("launcher-reasoning-value")
        .expect("the chosen stop is named");
    let bar = cx
        .debug_bounds("launcher-reasoning-track")
        .expect("the bar");
    assert!(name.bottom() <= bar.origin.y, "the name sits above the bar");
    assert!(
        name.right() <= bar.right() + px(0.5) && name.right() >= bar.right() - px(40.),
        "the last stop's name is flush right over its segment"
    );

    let codex_route = prefs.read_with(cx, |p, _| {
        p.state
            .agent_routing
            .routes
            .get("codex")
            .cloned()
            .expect("codex route persisted")
    });
    assert_eq!(codex_route.model_id.as_deref(), Some("o3"));
    assert_eq!(codex_route.effort.as_deref(), Some("xhigh"));

    // 3. Switching provider live to Cursor (the rail keeps the menu open)
    // shows Cursor's models; selecting Composer, which has no reasoning
    // setting, keeps the menu open and shows no bar at all.
    open_agent_list(cx);
    click(cx, "launcher-agent-cursor");
    assert!(cx.debug_bounds("launcher-model-0").is_some());
    click(cx, "launcher-model-1");
    assert!(cx.debug_bounds("launcher-agent-popover").is_some());
    assert!(cx.debug_bounds("launcher-reasoning-footer").is_none());
    assert!(cx.debug_bounds("launcher-effort-0").is_none());
    card_holds(cx, "for a model without a reasoning bar");
    let cursor_route = prefs.read_with(cx, |p, _| {
        p.state
            .agent_routing
            .routes
            .get("cursor")
            .cloned()
            .expect("cursor route persisted")
    });
    assert_eq!(cursor_route.model_id.as_deref(), Some("composer"));

    // 4. Switching back live to Codex restores Codex's saved o3 / Extra high intact.
    click(cx, "launcher-agent-codex");
    card_holds(cx, "after switching Agents");
    let controls = launcher.read_with(cx, |l, cx| l.active_controls(cx));
    assert_eq!(
        controls
            .iter()
            .find(|c| c.id == AgentSessionControlId::Model)
            .and_then(|c| c.value.as_deref()),
        Some("o3")
    );
    assert_eq!(
        controls
            .iter()
            .find(|c| c.id == AgentSessionControlId::Effort)
            .and_then(|c| c.value.as_deref()),
        Some("xhigh")
    );
}

/// The first screen's title keeps one size at every width: a narrow stage
/// truncates it, never shrinks it.
#[gpui::test]
fn the_launcher_title_keeps_its_size_on_a_narrow_stage(cx: &mut TestAppContext) {
    crate::localization::set_current("en");
    let (workbench, launcher, cx) = compose(cx);
    launcher.update(cx, |l, cx| {
        l.show_local(PathBuf::from("/project"), cx);
        l.discovery_override = true;
        l.scanning = false;
        cx.notify();
    });
    workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    let heading = |cx: &mut VisualTestContext, width: f32| {
        cx.simulate_resize(size(px(width), px(700.)));
        cx.update(|w, cx| w.draw(cx).clear(cx));
        cx.debug_bounds("launcher-heading")
            .expect("the title renders")
            .size
            .height
    };
    let wide = heading(cx, 1000.);
    let narrow = heading(cx, 380.);
    assert_eq!(wide, narrow, "the title is one size at every width");
}

#[gpui::test]
fn ade_place_picker_opens_tree_expands_subfolders_and_widens_via_breadcrumb(
    cx: &mut TestAppContext,
) {
    crate::localization::set_current("en");
    let root_dir = tempfile::tempdir().unwrap();
    let repo = root_dir.path().join("puppyone-qubits");
    let sub_rust = repo.join("puppy-one-rust");
    let sub_src = sub_rust.join("src");
    let sub_electron = repo.join("electron");
    let downloads = root_dir.path().join("Downloads");
    std::fs::create_dir_all(&sub_src).unwrap();
    std::fs::create_dir_all(&sub_electron).unwrap();
    std::fs::create_dir_all(&downloads).unwrap();

    let (workbench, launcher, cx) = compose(cx);
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1100.), px(780.)));

    let prefs = cx.update(|_, cx| {
        cx.new(|_| {
            let mut store = PreferencesStore::memory();
            store.state.add_recent_projects(std::slice::from_ref(&downloads), 100);
            store.state.add_recent_projects(std::slice::from_ref(&repo), 200);
            store
        })
    });
    let home = crate::platform::paths::home_dir();
    workbench.update(cx, |w, _| w.set_global_tabs(true));
    launcher.update(cx, |l, cx| {
        l.set_preference_store(prefs.clone(), cx);
        l.show_local(home.clone(), cx);
        l.discovery_override = true;
        l.scanning = false;
        cx.notify();
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();

    let draw = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|w, cx| w.draw(cx).clear(cx));
    };
    draw(cx);

    // 1. Centered display heading sits visibly above the place tray & composer.
    let heading = cx
        .debug_bounds("launcher-heading")
        .expect("ADE homepage title renders");
    let trigger = cx
        .debug_bounds("launcher-folder")
        .expect("ADE place trigger renders");
    let composer = cx
        .debug_bounds("launcher-composer-input")
        .expect("composer renders");
    assert!(
        heading.size.height > px(1.) && heading.bottom() < trigger.top(),
        "centered display title sits visibly above the place tray: heading={heading:?} trigger={trigger:?}"
    );
    assert!(
        trigger.bottom() < composer.top(),
        "place trigger sits cleanly above composer: trigger={trigger:?} composer={composer:?}"
    );
    assert!(cx.debug_bounds("launcher-folder-menu").is_none());

    // 2. Clicking the trigger opens the v2.1 tree menu flush-left beneath it.
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    // Allow background directory scan to complete and repaint.
    draw(cx);
    let menu = cx
        .debug_bounds("launcher-folder-menu")
        .expect("v2.1 tree menu opens");
    assert!(
        (menu.left() - trigger.left()).abs() <= px(2.),
        "menu aligns flush-left with trigger: menu={menu:?} trigger={trigger:?}"
    );
    assert!(
        menu.top() >= trigger.bottom(),
        "menu opens below trigger: menu={menu:?} trigger={trigger:?}"
    );
    assert!(cx.debug_bounds("place-machine-local").is_some());
    assert!(cx.debug_bounds("place-local-add-folder").is_some());
    assert!(
        cx.debug_bounds("place-cloud-setup").is_some(),
        "Cloud computer shows Set up when not ready"
    );

    let repo_row_sel: &'static str =
        Box::leak(format!("place-local-folder:{}", repo.display()).into_boxed_str());
    let repo_caret_sel: &'static str =
        Box::leak(format!("place-local-caret:{}", repo.display()).into_boxed_str());
    let sub_rust_sel: &'static str =
        Box::leak(format!("place-local-folder:{}", sub_rust.display()).into_boxed_str());
    let sub_electron_sel: &'static str =
        Box::leak(format!("place-local-folder:{}", sub_electron.display()).into_boxed_str());

    let repo_row = cx
        .debug_bounds(repo_row_sel)
        .expect("recent root folder renders under This Mac");
    assert!(
        cx.debug_bounds(sub_rust_sel).is_none(),
        "subfolders start collapsed"
    );

    // 3. Hovering and clicking the caret expands subfolders inline without closing menu.
    cx.simulate_mouse_move(repo_row.center(), None, Modifiers::none());
    draw(cx);
    let caret = cx
        .debug_bounds(repo_caret_sel)
        .expect("expandable folder reveals caret");
    cx.simulate_click(caret.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds("launcher-folder-menu").is_some(),
        "clicking caret keeps menu open"
    );
    let rust_row = cx
        .debug_bounds(sub_rust_sel)
        .expect("puppy-one-rust child renders after expand");
    assert!(cx.debug_bounds(sub_electron_sel).is_some());

    // 4. Clicking a subfolder selects that exact folder, closes menu, and shows
    //    the clickable parent breadcrumb segment without duplicating recent roots.
    cx.simulate_click(rust_row.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("launcher-folder-menu").is_none());
    workbench.read_with(cx, |w, _| {
        assert_eq!(
            w.tab_root(tab).map(PathBuf::as_path),
            Some(sub_rust.as_path())
        );
    });
    assert!(
        cx.debug_bounds("launcher-place-up-0").is_some(),
        "parent root segment is clickable in breadcrumb"
    );
    let recent_paths: Vec<PathBuf> = prefs.read_with(cx, |p, _| {
        p.state
            .recent_projects
            .iter()
            .map(|r| r.path.clone())
            .collect()
    });
    assert!(
        !recent_paths.contains(&sub_rust),
        "selecting subfolder touches ancestor root rather than duplicating subfolder at top level"
    );

    // 5. Reopening the menu (clicking the current leaf / chevron, not the
    //    ancestor breadcrumb) auto-expands the ancestor root so the selected
    //    subfolder is immediately visible; Escape dismisses it cleanly.
    let trigger = cx.debug_bounds("launcher-folder").unwrap();
    cx.simulate_click(
        point(trigger.right() - px(12.), trigger.center().y),
        Modifiers::none(),
    );
    draw(cx);
    draw(cx);
    assert!(cx.debug_bounds(sub_rust_sel).is_some());
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(
        cx.debug_bounds("launcher-folder-menu").is_none(),
        "Escape dismisses the place menu"
    );

    // 6. Clicking the parent breadcrumb segment widens directly to the parent root.
    let up = cx
        .debug_bounds("launcher-place-up-0")
        .expect("parent breadcrumb segment");
    cx.simulate_click(up.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("launcher-folder-menu").is_none());
    workbench.read_with(cx, |w, _| {
        assert_eq!(w.tab_root(tab).map(PathBuf::as_path), Some(repo.as_path()));
    });

    // 7. Clicking This Mac returns to the whole machine (home directory).
    let trigger = cx.debug_bounds("launcher-folder").unwrap();
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    let this_mac = cx
        .debug_bounds("place-machine-local")
        .expect("This Mac row");
    cx.simulate_click(this_mac.center(), Modifiers::none());
    draw(cx);
    workbench.read_with(cx, |w, _| {
        assert_eq!(w.tab_root(tab).map(PathBuf::as_path), Some(home.as_path()));
    });
}

#[gpui::test]
fn l1_launcher_cloud_accepts_pasted_and_dropped_images_enforces_limits_and_forwards_to_cloud_run(
    cx: &mut TestAppContext,
) {
    use crate::ui::form_input::PastedFiles;
    use crate::workspace::cloud::agent::{Client, Error, Event, Transport};
    use base64::Engine as _;
    use gpui::{Image, ImageFormat};
    use std::sync::{Arc, Mutex};

    struct RecordingCloudTransport {
        submitted_bodies: Arc<Mutex<Vec<serde_json::Value>>>,
    }
    impl Transport for RecordingCloudTransport {
        fn request(
            &self,
            req: crate::cloud::auth::model::ApiRequest,
        ) -> Result<serde_json::Value, Error> {
            if req.path.ends_with("/agents/runs") && req.method == "POST" {
                let body = req.body.clone().unwrap_or_else(|| serde_json::json!({}));
                self.submitted_bodies.lock().unwrap().push(body.clone());
                let prompt = body
                    .get("prompt")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_owned();
                return Ok(serde_json::json!({
                    "data": {
                        "id": "run-cloud-img-1",
                        "project_id": "project-a",
                        "session_id": "sess-cloud-img-1",
                        "status": "completed",
                        "prompt": prompt,
                        "output": "Analyzed image"
                    }
                }));
            }
            if req.path.contains("/agents/sessions") {
                return Ok(serde_json::json!({ "data": [] }));
            }
            Ok(serde_json::json!({ "data": {} }))
        }
        fn events(
            &self,
            _: &str,
            _: u64,
            _: &crate::cloud::auth::Cancellation,
        ) -> Result<Vec<Event>, Error> {
            Ok(Vec::new())
        }
    }

    crate::localization::set_current("en");
    let (workbench, launcher, cx) = compose(cx);
    cx.update(|window, _| window.activate_window());

    let submitted = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
    let receipts = tempfile::tempdir().unwrap();
    let hub = crate::features::cloud::Hub::new(
        Client::new(
            Arc::new(RecordingCloudTransport {
                submitted_bodies: submitted.clone(),
            }),
            "project-a".into(),
            "workbench-a".into(),
        ),
        "cloud-launcher-multimodal".into(),
        receipts.path().to_path_buf(),
        Box::new(|| {}),
    );

    let cloud_root = MachineId::cloud_tab_root("project-a");
    workbench.update(cx, |w, _| w.set_global_tabs(true));
    launcher.update(cx, |l, cx| {
        l.show_local(crate::platform::paths::home_dir(), cx);
        l.open_hub_for_test(hub);
        l.discovery_override = true;
        l.scanning = false;
        cx.notify();
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    workbench.update(cx, |w, cx| {
        w.set_tab_root(tab, cloud_root.clone(), cx);
    });
    let slot = LauncherSlot::Tab(tab);

    cx.run_until_parked();
    cx.update(|w, cx| w.draw(cx).clear(cx));

    // Cloud L1 launcher exposes the `+` attach trigger.
    assert!(
        cx.debug_bounds("launcher-attach-trigger").is_some(),
        "Cloud L1 launcher should expose the attach trigger for images"
    );

    // 1. Paste a valid PNG image into the Cloud launcher composer.
    let png_bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3];
    let pasted = PastedFiles {
        images: vec![Image::from_bytes(ImageFormat::Png, png_bytes.clone())],
        paths: vec![],
    };
    launcher.update_in(cx, |l, w, cx| {
        l.paste_files(slot, 0, Some(tab), &pasted, w, cx);
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("launcher-attachment:pasted-image-1.png")
            .is_some(),
        "pasted PNG should render on the Cloud launcher visual shelf"
    );

    // 2. External drop of 1 valid JPEG + 1 unsupported .txt stages only the JPEG and sets notice.
    let ext = tempfile::tempdir().unwrap();
    let ext_jpg = ext.path().join("photo.jpg");
    let ext_txt = ext.path().join("notes.txt");
    std::fs::write(&ext_jpg, b"\xff\xd8\xff\xe0jpgdata").unwrap();
    std::fs::write(&ext_txt, "not an image").unwrap();
    launcher.update_in(cx, |l, w, cx| {
        l.add_external_paths(
            slot,
            0,
            Some(tab),
            vec![ext_jpg.clone(), ext_txt.clone()],
            w,
            cx,
        );
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("launcher-attachment:photo.jpg").is_some(),
        "dropped JPEG should stage on Cloud launcher"
    );
    let staged_after_drop = launcher.read_with(cx, |l, _| l.build_cloud_attachments(slot));
    assert_eq!(staged_after_drop.len(), 2);

    // 3. Enforces max_images (4) per turn.
    let extra = PastedFiles {
        images: vec![
            Image::from_bytes(ImageFormat::Png, vec![1, 2, 3]),
            Image::from_bytes(ImageFormat::Png, vec![4, 5, 6]),
            Image::from_bytes(ImageFormat::Png, vec![7, 8, 9]),
        ],
        paths: vec![],
    };
    launcher.update_in(cx, |l, w, cx| {
        l.paste_files(slot, 0, Some(tab), &extra, w, cx);
    });
    let capped = launcher.read_with(cx, |l, _| l.build_cloud_attachments(slot));
    assert_eq!(capped.len(), 4, "Cloud launcher must cap at 4 images");

    // 4. Keep only the first pasted PNG, enter a prompt, and submit to Cloud.
    let extra_ids: Vec<String> = launcher.read_with(cx, |l, _| {
        l.pages
            .get(&slot)
            .unwrap()
            .attachments
            .iter()
            .skip(1)
            .map(|a| a.id.clone())
            .collect()
    });
    launcher.update_in(cx, |l, w, cx| {
        for id in extra_ids {
            l.remove_attachment(slot, &id, w, cx);
        }
        let input = l.ensure_page_input(slot, 0, Some(tab), w, cx);
        input.update(cx, |i, cx| i.insert_text("Explain this chart", w, cx));
        l.submit_hero(slot, 0, Some(tab), w, cx);
    });

    // Wait for background Cloud submit thread to hit our RecordingCloudTransport.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while submitted.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let bodies = submitted.lock().unwrap();
    assert_eq!(bodies.len(), 1, "expected 1 POST /agents/runs submission");
    assert_eq!(bodies[0]["prompt"], "Explain this chart");
    let attachments = bodies[0]["attachments"]
        .as_array()
        .expect("attachments array sent to Cloud");
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0]["kind"], "image");
    assert_eq!(attachments[0]["mime_type"], "image/png");
    assert_eq!(
        attachments[0]["data_base64"],
        base64::engine::general_purpose::STANDARD.encode(&png_bytes)
    );
}

#[gpui::test]
fn l1_launcher_cloud_allows_image_only_submit_without_text(cx: &mut TestAppContext) {
    use crate::ui::form_input::PastedFiles;
    use crate::workspace::cloud::agent::{Client, Error, Event, Transport};
    use gpui::{Image, ImageFormat};
    use std::sync::{Arc, Mutex};

    struct RecordingCloudTransport {
        submitted_bodies: Arc<Mutex<Vec<serde_json::Value>>>,
    }
    impl Transport for RecordingCloudTransport {
        fn request(
            &self,
            req: crate::cloud::auth::model::ApiRequest,
        ) -> Result<serde_json::Value, Error> {
            if req.path.ends_with("/agents/runs") && req.method == "POST" {
                let body = req.body.clone().unwrap_or_else(|| serde_json::json!({}));
                self.submitted_bodies.lock().unwrap().push(body);
                return Ok(serde_json::json!({
                    "data": {
                        "id": "run-cloud-img-only",
                        "project_id": "project-b",
                        "session_id": "sess-cloud-img-only",
                        "status": "completed",
                        "prompt": "",
                        "output": "Got image"
                    }
                }));
            }
            if req.path.contains("/agents/sessions") {
                return Ok(serde_json::json!({ "data": [] }));
            }
            Ok(serde_json::json!({ "data": {} }))
        }
        fn events(
            &self,
            _: &str,
            _: u64,
            _: &crate::cloud::auth::Cancellation,
        ) -> Result<Vec<Event>, Error> {
            Ok(Vec::new())
        }
    }

    crate::localization::set_current("en");
    let (workbench, launcher, cx) = compose(cx);
    cx.update(|window, _| window.activate_window());

    let submitted = Arc::new(Mutex::new(Vec::<serde_json::Value>::new()));
    let receipts = tempfile::tempdir().unwrap();
    let hub = crate::features::cloud::Hub::new(
        Client::new(
            Arc::new(RecordingCloudTransport {
                submitted_bodies: submitted.clone(),
            }),
            "project-b".into(),
            "workbench-b".into(),
        ),
        "cloud-launcher-image-only".into(),
        receipts.path().to_path_buf(),
        Box::new(|| {}),
    );

    let cloud_root = MachineId::cloud_tab_root("project-b");
    workbench.update(cx, |w, _| w.set_global_tabs(true));
    launcher.update(cx, |l, cx| {
        l.show_local(crate::platform::paths::home_dir(), cx);
        l.open_hub_for_test(hub);
        l.discovery_override = true;
        l.scanning = false;
        cx.notify();
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    workbench.update(cx, |w, cx| {
        w.set_tab_root(tab, cloud_root, cx);
    });
    let slot = LauncherSlot::Tab(tab);

    let pasted = PastedFiles {
        images: vec![Image::from_bytes(ImageFormat::Png, vec![9, 8, 7, 6])],
        paths: vec![],
    };
    launcher.update_in(cx, |l, w, cx| {
        let _ = l.ensure_page_input(slot, 0, Some(tab), w, cx);
        l.paste_files(slot, 0, Some(tab), &pasted, w, cx);
        assert!(l.has_cloud_attachments(slot));
        l.submit_hero(slot, 0, Some(tab), w, cx);
    });

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while submitted.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let bodies = submitted.lock().unwrap();
    assert_eq!(
        bodies.len(),
        1,
        "image-only Cloud launcher submit must dispatch POST /agents/runs"
    );
    assert_eq!(bodies[0]["attachments"].as_array().unwrap().len(), 1);
}

#[gpui::test]
fn reopen_cloud_personal_byo_card_restores_codex_session_and_icon_at_0ms(cx: &mut TestAppContext) {
    use crate::agent::connections::legacy_runtime_registry::Runtime;
    use crate::features::cloud::ByoSessionRecord;
    use crate::workspace::cloud::agent::{Client, Error, Event, Run, RunSnapshot, Transport};
    use crate::workspace::cloud::personal_agent::{CliAgentId, ReasoningEffort};
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct ZeroCallTransport(AtomicUsize);
    impl Transport for ZeroCallTransport {
        fn request(
            &self,
            _: crate::cloud::auth::model::ApiRequest,
        ) -> Result<serde_json::Value, Error> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(Error {
                status: Some(404),
                code: Some("not_found"),
                request_id: None,
                unknown: false,
                message: "unexpected hosted call".into(),
            })
        }
        fn events(
            &self,
            _: &str,
            _: u64,
            _: &crate::cloud::auth::Cancellation,
        ) -> Result<Vec<Event>, Error> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(Vec::new())
        }
    }

    let (workbench, launcher, cx) = compose(cx);
    let dir = tempfile::tempdir().unwrap();
    let storage = "cloud-byo-reopen-test";
    let transport = Arc::new(ZeroCallTransport(AtomicUsize::new(0)));
    let hub = crate::features::cloud::Hub::new(
        Client::new_optional(transport.clone(), "proj-bondi".into(), None),
        storage.into(),
        dir.path().to_path_buf(),
        Box::new(|| {}),
    );

    let mut provider_sessions = HashMap::new();
    provider_sessions.insert(CliAgentId::Codex, "codex-thread-e2e".into());
    let record = ByoSessionRecord {
        version: 1,
        session_id: "byo-session-e2e".into(),
        project_id: "proj-bondi".into(),
        cli: CliAgentId::Codex,
        runtime_id: "cloud-byo-codex".into(),
        model: Some("gpt-5.4".into()),
        reasoning_effort: Some(ReasoningEffort::High),
        title: "你能操纵电脑吗?".into(),
        created_at: "2026-12-07T01:00:00Z".into(),
        updated_at: "2026-12-07T01:00:05Z".into(),
        updated_at_ms: 1_765_000_005_000,
        next_seq: 2,
        provider_sessions,
        runs: vec![Run {
            id: "byo-run-1".into(),
            project_id: "proj-bondi".into(),
            workbench_id: None,
            agent_id: "codex".into(),
            session_id: "byo-session-e2e".into(),
            user_id: None,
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
                text: Some("可以操作云端终端。".into()),
                code: None,
            },
            publication: None,
            tools: Some(Vec::new()),
            created_at: "2026-12-07T01:00:00Z".into(),
            updated_at: "2026-12-07T01:00:05Z".into(),
        }],
    };
    crate::features::cloud::byo_store_save_for_test(dir.path(), storage, &record);
    crate::features::cloud::byo_store_clear_memory_for_test();

    let cloud_root = MachineId::cloud_tab_root("proj-bondi");
    workbench.update(cx, |w, _| w.set_global_tabs(true));
    launcher.update(cx, |l, cx| {
        l.open_hub_for_test(hub);
        cx.notify();
    });

    let retained_in = RetainedItem::Chat {
        runtime: Runtime::from_static("codex").to_provider_id(),
        thread: Some("byo-session-e2e".into()),
        title: "你能操纵电脑吗?".into(),
        runtime_id: Some("codex".into()),
    };
    let opened = workbench.update_in(cx, |w, window, cx| {
        w.open_retained(cloud_root.clone(), retained_in.clone(), window, cx)
    });
    assert!(
        opened.is_some(),
        "reopening Cloud BYO card must succeed at 0ms"
    );
    cx.run_until_parked();

    assert_eq!(
        transport.0.load(Ordering::SeqCst),
        0,
        "reopening a persisted Cloud Personal BYO card must never hit Hosted Control Plane"
    );

    let tabs = workbench.read_with(cx, |w, cx| w.global_tabs(cx));
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].title, "你能操纵电脑吗?");
    assert_eq!(tabs[0].icon_key.as_deref(), Some("codex"));
    assert_eq!(tabs[0].retained.as_ref(), Some(&retained_in));
}
