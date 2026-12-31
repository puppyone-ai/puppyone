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
        for _ in 0..8 {
            w.lab_retained(
                RetainedItem::Chat {
                    runtime:
                        crate::agent::contract::runtime::Runtime::from_static(
                            "codex",
                        )
                        .to_provider_id(),
                    thread: None,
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

#[gpui::test]
fn unauthenticated_cloud_history_stays_on_the_launcher_instead_of_creating_a_new_chat(
    cx: &mut TestAppContext,
) {
    let (workbench, launcher, cx) = compose(cx);
    let root = tempfile::tempdir().unwrap();
    launcher.update(cx, |l, cx| {
        l.show_local(root.path().to_path_buf(), cx);
        l.open_cloud_project_for_test("project-a");
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    let target = HistoryTarget {
        id: "removed-session".into(),
        title: "Saved".into(),
        icon_key: None,
        payload: AgentChatHistoryPayload {
            runtime_id: "puppyone-agent".into(),
            session_id: "removed-session".into(),
        },
    };
    launcher.update_in(cx, |l, window, cx| {
        l.history_event(tab, &HistoryBrowserEvent::Open(target), window, cx);
    });
    workbench.read_with(cx, |w, _| {
        assert!(
            w.is_launcher(root.path(), tab),
            "an unreachable cloud computer must stay on the launcher"
        );
        assert!(
            w.can_create(ItemKind::Chat),
            "failure releases the preparation"
        );
    });
}

#[gpui::test]
fn hosted_history_obeys_the_chat_limit_before_allocating_receipts(cx: &mut TestAppContext) {
    let (workbench, launcher, cx) = compose(cx);
    let root = tempfile::tempdir().unwrap();
    launcher.update(cx, |l, cx| {
        l.show_local(root.path().to_path_buf(), cx);
        l.open_cloud_project_for_test("project-a");
    });
    let tab = workbench.update(cx, |w, cx| {
        for _ in 0..8 {
            w.lab_retained(
                RetainedItem::Chat {
                    runtime:
                        crate::agent::contract::runtime::Runtime::from_static(
                            "codex",
                        )
                        .to_provider_id(),
                    thread: None,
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
            runtime_id: "puppyone-agent".into(),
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
    use crate::agent::contract::runtime::Runtime;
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

#[gpui::test]
fn startup_warms_only_the_selected_local_agent_once(cx: &mut TestAppContext) {
    use crate::agent::contract::runtime::Runtime;
    let (_workbench, launcher, cx) = compose(cx);
    let root = tempfile::tempdir().unwrap();
    let prefs = cx.update(|_, cx| {
        cx.new(|_| {
            let mut store = PreferencesStore::memory();
            store.state.agent_routing = store.state.agent_routing.select_runtime(Some("codex"));
            store
        })
    });
    launcher.update(cx, |l, cx| {
        l.discovery_override = true;
        l.scanning = false;
        l.installations = vec![Installation {
            runtime: Runtime::from_static("codex"),
            id: "codex",
            label: "Codex".into(),
            executable: PathBuf::from("/fixture/codex"),
            chat: true,
        }];
        l.set_preference_store(prefs, cx);
        assert!(l.model_checks.is_empty());
        l.show_local(root.path().to_owned(), cx);
        l.show_local(root.path().to_owned(), cx);
    });
    cx.run_until_parked();
    launcher.read_with(cx, |l, _| assert_eq!(l.model_checks, ["codex"]));
}

/// Without a usable local folder there is no startup check or prepared chat.
/// Opening the session menu checks the active Agent;
/// one that needs a sign-in wears a "!" on the composer's trigger and on its
/// mark in the rail, and its card offers the sign-in in place of models.
#[gpui::test]
fn invalid_roots_skip_prewarm_and_a_missing_sign_in_shows_a_mark(cx: &mut TestAppContext) {
    use crate::agent::contract::dto::{RuntimeInspection, RuntimeReadiness};
    use crate::agent::contract::runtime::Runtime;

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
        l.show_local(
            std::env::temp_dir().join("puppyone-nonexistent-project-dir"),
            cx,
        );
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

    // This folder does not exist, so no Agent is prewarmed.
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
    launcher.update(cx, |l, cx| {
        l.select_agent_live(LauncherSlot::Tab(tab), "codex".into(), cx)
    });
    draw(cx);
    assert_eq!(checks(cx).last().map(String::as_str), Some("codex"));
    assert!(cx.debug_bounds("launcher-agent-picker-attention").is_none());
}

/// `supports a standalone Chat launcher without exposing the Shell frame`:
/// a hosted Project's launcher offers its Agent only — no shell, no local
/// discovery to scan or to wait on.
#[gpui::test]
fn a_hosted_launcher_offers_its_agent_without_a_shell_or_local_discovery(cx: &mut TestAppContext) {
    let (workbench, launcher, cx) = compose(cx);
    launcher.update(cx, |l, cx| {
        l.open_cloud_project_for_test("project-a");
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

/// A Cloud Project's launcher with a fixture computer, shown in a new tab.
fn cloud_launcher<'a>(
    cx: &'a mut TestAppContext,
    project: &str,
) -> (
    Entity<AgentBench>,
    Entity<AgentBenchLauncher>,
    Id,
    &'a mut VisualTestContext,
) {
    let (workbench, launcher, cx) = compose(cx);
    launcher.update(cx, |l, cx| {
        l.open_cloud_project_for_test(project);
        l.show(PathBuf::from(project), cx);
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    (workbench, launcher, tab, cx)
}

/// `project`'s computer is reached and its Server runs `signed_in`.
fn computer_reached(cx: &mut VisualTestContext, project: &str, signed_in: &[&str]) {
    use crate::agent::contract::session_port::ProviderCapability;
    use po_client::application::computers::cloud::CloudComputerEndpoint;
    let offered = signed_in
        .iter()
        .map(|id| ProviderCapability {
            id: (*id).into(),
            display_name: (*id).into(),
            models: vec![format!("{id}-model")],
            ..ProviderCapability::default()
        })
        .collect();
    cx.update(|_, cx| {
        crate::features::cloud::global_computer_agents(cx).update(cx, |store, cx| {
            store.agents_mut().seed_reached(
                project,
                CloudComputerEndpoint {
                    device_id: po_server_runtime::testing::DEVICE.into(),
                    folder_id: po_server_runtime::testing::FOLDER.into(),
                    name: "Cloud computer".into(),
                },
                offered,
            );
            cx.notify();
        });
    });
}

fn choose_cli(cx: &mut VisualTestContext, project: &str, agent: &str) {
    cx.update(|_, cx| {
        crate::features::cloud::global_computer_agents(cx).update(cx, |store, cx| {
            store.select_agent(project, Some(agent.into()), cx)
        });
    });
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
}

#[gpui::test]
fn permission_picker_is_bound_to_the_offering_cloud_computer(cx: &mut TestAppContext) {
    use crate::agent::contract::session_port::{ProviderCapability, permission};
    use po_client::application::computers::cloud::CloudComputerEndpoint;
    let project = "project-modes";
    let (_bench, launcher, tab, cx) = cloud_launcher(cx, project);
    let slot = LauncherSlot::Tab(tab);
    let reached = |cx: &mut VisualTestContext, device: &str| {
        cx.update(|_, cx| {
            crate::features::cloud::global_computer_agents(cx).update(cx, |s, cx| {
                s.agents_mut().seed_reached(
                    project,
                    CloudComputerEndpoint {
                        device_id: device.into(),
                        folder_id: "folder".into(),
                        name: "Cloud".into(),
                    },
                    vec![ProviderCapability {
                        id: "codex".into(),
                        modes: vec![permission::DEFAULT.into(), permission::UNTRUSTED.into()],
                        ..Default::default()
                    }],
                );
                cx.notify();
            });
        });
    };
    reached(cx, "first");
    draw(cx);
    assert!(cx.debug_bounds("launcher-permission").is_none());
    choose_cli(cx, project, "codex");
    draw(cx);
    for selector in ["launcher-permission", "launcher-permission-1"] {
        let target = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(target, Modifiers::none());
        cx.run_until_parked();
        draw(cx);
    }
    let selected = |cx: &mut VisualTestContext| {
        launcher.read_with(cx, |l, cx| {
            l.draft_permission(slot, "codex", Some(project), cx)
        })
    };
    assert_eq!(selected(cx), Ok(Some(permission::UNTRUSTED.into())));
    reached(cx, "replacement");
    assert_eq!(selected(cx), Err(()));
}

#[gpui::test]
fn cloud_launcher_picker_shows_the_computers_clis_sign_in_and_models(cx: &mut TestAppContext) {
    const PROJECT: &str = "project-computer-picker";
    let (_workbench, launcher, tab, cx) = cloud_launcher(cx, PROJECT);
    // Codex is kept by the computer's Server but nobody signed it in there.
    computer_reached(cx, PROJECT, &["claude"]);
    choose_cli(cx, PROJECT, "codex");
    launcher.update(cx, |l, cx| {
        l.set_picker_open(LauncherSlot::Tab(tab), true, cx);
    });
    draw(cx);
    assert!(
        cx.debug_bounds("launcher-agent-puppyone-cloud-agent")
            .is_some()
    );
    assert!(cx.debug_bounds("launcher-agent-codex").is_some());
    assert!(cx.debug_bounds("launcher-agent-claude").is_some());
    assert!(cx.debug_bounds("launcher-agent-github-copilot").is_some());
    assert!(cx.debug_bounds("cloud-computer-sign-in").is_some());
    // The picker positions its action after measuring the menu.
    cx.run_until_parked();
    draw(cx);
    let sign_in = cx.debug_bounds("launcher-setup-action").unwrap().center();
    cx.simulate_mouse_move(sign_in, None, Modifiers::none());
    draw(cx);
    let sign_in = cx.debug_bounds("launcher-setup-action").unwrap().center();

    // The card's one button opens the sign-in there and closes the menu.
    cx.simulate_click(sign_in, Modifiers::none());
    draw(cx);
    assert!(!launcher.read_with(cx, |l, _| l.is_picker_open(LauncherSlot::Tab(tab))));
    let signing_in = cx.update(|_, cx| {
        crate::features::cloud::global_computer_agents(cx)
            .read(cx)
            .project(PROJECT)
            .and_then(|p| p.signing_in.clone())
    });
    assert_eq!(signing_in.as_deref(), Some("codex"));

    // Signed in there: Codex lists its Server's models instead of the card.
    cx.update(|_, cx| {
        crate::features::cloud::global_computer_agents(cx).update(cx, |store, _| {
            let _ = store.agents_mut().sign_in_ended(PROJECT, "codex", None);
        });
    });
    computer_reached(cx, PROJECT, &["claude", "codex"]);
    launcher.update(cx, |l, cx| {
        l.set_picker_open(LauncherSlot::Tab(tab), true, cx);
    });
    draw(cx);
    assert!(cx.debug_bounds("launcher-model-0").is_some());
    assert!(cx.debug_bounds("cloud-computer-sign-in").is_none());
}

#[gpui::test]
fn cloud_launcher_shows_one_status_row_under_the_composer_until_ready(cx: &mut TestAppContext) {
    use po_client::application::computers::cloud::ComputerState;
    const PROJECT: &str = "project-status-row";
    let (_workbench, _launcher, _tab, cx) = cloud_launcher(cx, PROJECT);
    let state = |cx: &mut VisualTestContext, state: ComputerState| {
        cx.update(|_, cx| {
            crate::features::cloud::global_computer_agents(cx).update(cx, |store, cx| {
                store.lab_set_state(PROJECT, state);
                cx.notify();
            });
        });
    };

    // 1. Not signed in there: one row under the composer with the sign-in.
    computer_reached(cx, PROJECT, &[]);
    choose_cli(cx, PROJECT, "codex");
    draw(cx);
    let row = cx.debug_bounds("cloud-status-row").expect("status row");
    let composer = cx
        .debug_bounds("launcher-agent-picker")
        .expect("composer trigger");
    assert!(
        row.top() > composer.bottom(),
        "the row sits under the composer"
    );
    assert!(cx.debug_bounds("cloud-status-sign-in").is_some());
    assert!(cx.debug_bounds("cloud-status-check-again").is_some());

    // 2. A computer without a Server: said once, Check again, no sign-in.
    state(cx, ComputerState::NoServer);
    draw(cx);
    assert!(cx.debug_bounds("cloud-status-row").is_some());
    assert!(cx.debug_bounds("cloud-status-check-again").is_some());
    assert!(cx.debug_bounds("cloud-status-sign-in").is_none());

    // 3. It failed: Retry.
    state(cx, ComputerState::Failed("boom".into()));
    draw(cx);
    assert!(cx.debug_bounds("cloud-status-retry").is_some());

    // 4. Signed in there: the row goes away.
    computer_reached(cx, PROJECT, &["codex"]);
    draw(cx);
    assert!(cx.debug_bounds("cloud-status-row").is_none());
}

#[gpui::test]
fn a_message_sent_before_sign_in_waits_and_goes_out_once_signed_in(cx: &mut TestAppContext) {
    use crate::features::cloud::agent_compute::testing;
    const PROJECT: &str = "project-auto-send";
    let (workbench, launcher, tab, cx) = cloud_launcher(cx, PROJECT);
    workbench.update(cx, |w, _| w.set_global_tabs(true));
    let computer = testing::computer(true, &[]);
    cx.update(|_, cx| {
        let store = crate::features::cloud::global_computer_agents(cx);
        testing::install(&store, &computer, cx);
    });
    let slot = LauncherSlot::Tab(tab);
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
        launcher.read_with(cx, |l, _| l.has_pending_computer_send(slot, PROJECT))
    };
    let signing_in = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            crate::features::cloud::global_computer_agents(cx)
                .read(cx)
                .project(PROJECT)
                .and_then(|p| p.signing_in.clone())
        })
    };

    computer_reached(cx, PROJECT, &["claude"]);
    choose_cli(cx, PROJECT, "codex");

    // Sent before Codex is signed in there: the text stays, the send waits,
    // and the send itself opens the sign-in.
    send(cx, "Fix the flaky test");
    assert_eq!(text(cx), "Fix the flaky test");
    assert!(waiting(cx));
    assert_eq!(signing_in(cx).as_deref(), Some("codex"));

    // Choosing another Agent drops the waiting send; the text stays.
    choose_cli(cx, PROJECT, "claude");
    assert!(!waiting(cx));
    assert_eq!(text(cx), "Fix the flaky test");

    // Back on Codex, send again: it waits on the open sign-in without
    // opening another; once Codex is signed in there it goes out alone, to
    // the computer's Server.
    choose_cli(cx, PROJECT, "codex");
    send(cx, "Fix the flaky test");
    assert!(waiting(cx));
    computer.host.sign_in("codex");
    cx.update(|_, cx| {
        crate::features::cloud::global_computer_agents(cx).update(cx, |store, cx| {
            let _ = store.agents_mut().sign_in_ended(PROJECT, "codex", None);
            cx.notify();
        });
    });
    computer_reached(cx, PROJECT, &["claude", "codex"]);
    cx.run_until_parked();
    assert!(!waiting(cx), "the waiting send went out");
    assert_eq!(text(cx), "", "the composer was emptied by the send");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while computer.host.turns.lock().unwrap().is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "the Server never ran it"
        );
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        *computer.host.turns.lock().unwrap(),
        vec![("codex".to_owned(), "Fix the flaky test".to_owned())]
    );
}

/// `uses detected ... and keeps Terminal in the same launch group`,
/// `switches the same frame to Chat recipes`, `renders only detected ids`:
/// the session menu's rail lists the detected Agents in catalog order, then
/// the Built-in Agent, then, under a short hairline, the Agent one install
/// away, whether or not discovery failed; an Agent that was not detected and
/// is not one install away has no mark, and nothing hangs under the composer.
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
                    runtime: crate::agent::contract::runtime::Runtime::PUPPYONE,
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
        let built_in = top(cx, "launcher-agent-puppyone-agent").expect("built-in");
        let divider = top(cx, "launcher-agents-installable").expect("the hairline");
        let offered = top(cx, &format!("launcher-agent-{suggested}")).expect("one install away");
        assert!(built_in < divider && divider < offered, "{built_in:?} {divider:?} {offered:?}");
        assert_eq!(top(cx, "launcher-setup"), None, "no setup rows under the composer");
        assert_eq!(top(cx, &format!("agent-setup-activate:{suggested}")), None);
        assert!(top(cx, "launcher-shell").is_some());
        for absent in ["claude", "cursor", "opencode", "pi"]
            .into_iter()
            .filter(|id| *id != suggested)
        {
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
        crate::agent::contract::runtime::Runtime::PUPPYONE.icon_key();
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
    use crate::agent::contract::runtime::Runtime;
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

/// An Agent one install away waits greyed in the session menu's rail
/// (`local-agent-picker/v1.2.html`): choosing it shows its install in the
/// models' place and keeps the Agent in use; Install starts this app's
/// install at once and the menu follows it; once discovery finds the Agent,
/// it becomes the page's Agent.
#[gpui::test]
fn an_agent_one_install_away_installs_from_the_session_menu(cx: &mut TestAppContext) {
    use crate::agent::contract::runtime::Runtime;
    use crate::platform::local_agent_setup::companion::Presence;
    use crate::platform::local_agent_setup::{Observation, ObservationStatus};
    crate::localization::set_current("en");
    let (workbench, launcher, cx) = compose(cx);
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
    let slot = LauncherSlot::Tab(tab);
    let built_in = Installation {
        runtime: Runtime::PUPPYONE,
        id: agents::BUILT_IN_AGENT_ID,
        label: agents::BUILT_IN_AGENT_LABEL.into(),
        executable: PathBuf::new(),
        chat: true,
    };
    launcher.update(cx, |l, cx| {
        l.discovery_override = true;
        l.scanning = false;
        l.installations = vec![built_in.clone()];
        l.observations = agents::local_agents()
            .iter()
            .map(|a| Observation::new(a.id, ObservationStatus::NotFound))
            .collect();
        l.set_picker_open(slot, true, cx);
        cx.notify();
    });
    let draw = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|w, cx| w.draw(cx).clear(cx));
    };
    let click = |cx: &mut VisualTestContext, selector: &'static str| {
        let bounds = cx.debug_bounds(selector).expect(selector);
        cx.simulate_click(bounds.center(), Modifiers::none());
        draw(cx);
    };
    let active = |cx: &mut VisualTestContext| {
        launcher.read_with(cx, |l, _| l.active_installation().map(|i| i.id))
    };
    draw(cx);
    draw(cx);
    let mark: &'static str = Box::leak(format!("launcher-agent-{suggested}").into_boxed_str());
    assert!(cx.debug_bounds("launcher-agents-installable").is_some());
    assert!(cx.debug_bounds(mark).is_some(), "the rail offers it");
    assert!(cx.debug_bounds("launcher-install").is_none());

    // Choosing it shows its install; the Agent in use stays.
    click(cx, mark);
    assert_eq!(active(cx), Some(agents::BUILT_IN_AGENT_ID));
    assert!(cx.debug_bounds("launcher-install").is_some(), "its install");
    assert!(cx.debug_bounds("launcher-setup-mark").is_some());
    assert!(cx.debug_bounds("launcher-model-default").is_none());
    // The reviewed Cursor and Codex installers are macOS-only. On other
    // platforms the primary action itself must open the official guide.
    let route = crate::platform::local_agent_setup::route(suggested).unwrap();
    let recipe = route.recipe(
        crate::platform::local_agent_setup::platform(),
        crate::platform::local_agent_setup::arch(),
    );
    assert_eq!(recipe.is_some(), cfg!(target_os = "macos"));
    if recipe.is_none() {
        assert!(cx.debug_bounds("launcher-setup-link").is_none());
        assert!(route.guide_url.starts_with("https://"));
        click(cx, "launcher-setup-action");
        assert_eq!(cx.opened_url().as_deref(), Some(route.guide_url));
        assert_eq!(active(cx), Some(agents::BUILT_IN_AGENT_ID));
        assert_eq!(launcher.read_with(cx, |l, _| l.install_follow), None);
        assert!(cx.update(|_, cx| {
            crate::features::local_agents::activation_store(cx)
                .read(cx)
                .snapshot
                .operations
                .is_empty()
        }));
        return;
    }
    assert!(cx.debug_bounds("launcher-setup-link").is_some(), "the official guide");

    // Install starts at once (no consent dialog) and the menu stays on it.
    click(cx, "launcher-setup-action");
    assert!(cx.debug_bounds("activation-cancel").is_none(), "no dialog");
    assert!(launcher.read_with(cx, |l, _| l.is_picker_open(slot)));
    let started = cx.update(|_, cx| {
        crate::features::local_agents::activation_store(cx)
            .read(cx)
            .snapshot
            .operations
            .iter()
            .any(|o| o.setup_id == suggested)
    });
    assert!(started, "this app's install of it");
    assert_eq!(
        launcher.read_with(cx, |l, _| l.install_follow),
        Some((slot, suggested))
    );
    // Tests never install anything: the install stops and says so.
    assert!(
        cx.debug_bounds("launcher-installing").is_some()
            || cx.debug_bounds("launcher-install-failed").is_some()
    );

    // Closing the menu forgets the preview: it opens on the Agent in use.
    launcher.update(cx, |l, cx| l.set_picker_open(slot, false, cx));
    assert_eq!(
        launcher.read_with(cx, |l, _| l.pages.get(&slot).and_then(|p| p.install_preview)),
        None
    );

    // Discovery finds it: it becomes this page's Agent.
    let found = agents::local_agents()
        .iter()
        .find(|a| a.id == suggested)
        .unwrap();
    launcher.update(cx, |l, cx| {
        l.installations = vec![
            Installation {
                runtime: found.runtime,
                id: found.id,
                label: found.label.into(),
                executable: PathBuf::from(format!("/fixture/{suggested}")),
                chat: true,
            },
            built_in.clone(),
        ];
        l.follow_install(cx);
    });
    assert_eq!(active(cx), Some(suggested));
    assert_eq!(launcher.read_with(cx, |l, _| l.install_follow), None);
}

/// An Agent that offers its default model only (Claude Code whose
/// `availableModels` names none of its own) shows that one row and a quiet
/// note saying why; a longer list has no note.
#[gpui::test]
fn an_agent_offering_only_its_default_model_says_why(cx: &mut TestAppContext) {
    use crate::agent::contract::dto::{Capabilities, Model, RuntimeInspection};
    use crate::agent::contract::runtime::Runtime;
    crate::localization::set_current("en");
    let (workbench, launcher, cx) = compose(cx);
    cx.update(|window, _| window.activate_window());
    let prefs = cx.update(|_, cx| {
        cx.new(|_| {
            let mut store = PreferencesStore::memory();
            store.state.agent_routing = store.state.agent_routing.select_runtime(Some("claude"));
            store
        })
    });
    let model = |id: &str, label: &str| Model {
        id: id.into(),
        model: id.into(),
        display_name: label.into(),
        is_default: id == "default",
        ..Default::default()
    };
    let inspection = |models: Vec<Model>| RuntimeInspection {
        selected_runtime_id: Some("claude".into()),
        capabilities: Some(Capabilities {
            model_selection: true,
            ..Default::default()
        }),
        models,
        ..Default::default()
    };
    launcher.update(cx, |l, cx| {
        l.discovery_override = true;
        l.scanning = false;
        l.installations = vec![Installation {
            runtime: Runtime::from_static("claude"),
            id: "claude",
            label: "Claude Code".into(),
            executable: PathBuf::from("/fixture/claude"),
            chat: true,
        }];
        l.inspection_override
            .insert("claude".into(), inspection(vec![model("default", "Default")]));
        l.set_preference_store(prefs.clone(), cx);
        l.show_local(PathBuf::from("/project"), cx);
        cx.notify();
    });
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    let draw = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|w, cx| w.draw(cx).clear(cx));
    };
    launcher.update(cx, |l, cx| l.set_picker_open(LauncherSlot::Tab(tab), true, cx));
    draw(cx);
    draw(cx);
    assert!(cx.debug_bounds("launcher-model-0").is_some(), "the one row");
    let row = cx.debug_bounds("launcher-model-0").unwrap();
    let note = cx.debug_bounds("launcher-models-note").expect("why only Default");
    assert!(note.top() >= row.bottom(), "the note sits under the list");

    launcher.update(cx, |l, cx| {
        l.inspection_override.insert(
            "claude".into(),
            inspection(vec![model("default", "Default"), model("opus", "Opus")]),
        );
        cx.notify();
    });
    draw(cx);
    assert!(cx.debug_bounds("launcher-model-1").is_some());
    assert!(cx.debug_bounds("launcher-models-note").is_none());
}

/// An Agent whose models could not be read says why in the models' place
/// instead of a made-up "Default", wears the "!" on its mark and on the
/// trigger, and offers a check again.
#[gpui::test]
fn an_agent_whose_models_could_not_be_read_says_why(cx: &mut TestAppContext) {
    use crate::agent::contract::runtime::Runtime;
    crate::localization::set_current("en");
    let (workbench, launcher, cx) = compose(cx);
    cx.update(|window, _| window.activate_window());
    let prefs = cx.update(|_, cx| {
        cx.new(|_| {
            let mut store = PreferencesStore::memory();
            store.state.agent_routing = store.state.agent_routing.select_runtime(Some("claude"));
            store
        })
    });
    launcher.update(cx, |l, cx| {
        l.set_preference_store(prefs.clone(), cx);
        l.show_local(
            std::env::temp_dir().join("puppyone-nonexistent-project-dir"),
            cx,
        );
        l.discovery_override = true;
        l.scanning = false;
        l.installations = vec![Installation {
            runtime: Runtime::from_static("claude"),
            id: "claude",
            label: "Claude Code".into(),
            executable: PathBuf::from("/fixture/claude"),
            chat: true,
        }];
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
    let book = launcher.read_with(cx, |l, _| l.book.clone());
    book.update(cx, |book, cx| {
        book.record("claude", Err("Claude Code did not answer in 30 seconds.".into()), cx)
    });
    launcher.update(cx, |l, cx| l.set_picker_open(LauncherSlot::Tab(tab), true, cx));
    draw(cx);
    draw(cx);
    assert!(cx.debug_bounds("launcher-unavailable").is_some(), "why");
    assert!(cx.debug_bounds("launcher-model-default").is_none(), "no made-up Default");
    assert!(cx.debug_bounds("launcher-agent-claude-attention").is_some());
    assert!(cx.debug_bounds("launcher-agent-picker-attention").is_some());
    assert!(cx.debug_bounds("launcher-setup-link").is_some(), "open in a terminal");

    // Check again asks Claude Code afresh and keeps the menu open.
    let checks = launcher.read_with(cx, |l, _| l.model_checks.len());
    let again = cx.debug_bounds("launcher-setup-action").unwrap().center();
    cx.simulate_click(again, Modifiers::none());
    draw(cx);
    assert_eq!(launcher.read_with(cx, |l, _| l.model_checks.len()), checks + 1);
    assert!(launcher.read_with(cx, |l, _| l.is_picker_open(LauncherSlot::Tab(tab))));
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
    use crate::agent::contract::runtime::Runtime;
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
    use crate::agent::contract::runtime::Runtime;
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
    use crate::agent::contract::runtime::Runtime;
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
        l.show_local(
            std::env::temp_dir().join("puppyone-nonexistent-project-dir"),
            cx,
        );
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
    use crate::agent::contract::runtime::Runtime;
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
    cx.update(|w, cx| {
        let mut style = po_theme::visuals::Visuals::for_mode(true);
        style.attachments.card = 54.;
        style.attachments.remove_button = 26.;
        crate::ui::appearance::Appearance::default()
            .with_visuals(style.into())
            .apply(Some(w), cx);
        w.draw(cx).clear(cx);
    });
    let card = cx.debug_bounds("launcher-attachment:capture.png").unwrap();
    assert_eq!(card.size.width, px(54.));
    cx.simulate_mouse_move(card.center(), None, Modifiers::none());
    cx.update(|w, cx| w.draw(cx).clear(cx));
    let remove_img = cx
        .debug_bounds("launcher-attachment-remove:capture.png")
        .unwrap();
    assert_eq!(remove_img.size.width, px(26.));
    cx.simulate_click(remove_img.center(), Modifiers::none());
    cx.update(|w, cx| {
        crate::ui::appearance::Appearance::default().apply(Some(w), cx);
        w.draw(cx).clear(cx);
    });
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
    use crate::agent::contract::runtime::Runtime;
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
        SeededAttachment::InlineFile { name, .. } if name == "pasted-image-1.png"
    )));
}

#[gpui::test]
fn l1_launcher_shows_provider_parameter_pickers_persists_per_provider_routes_and_switches_cleanly(
    cx: &mut TestAppContext,
) {
    use crate::agent::contract::dto::{Capabilities, Mode, Model, RuntimeInspection};
    use crate::agent::contract::runtime::Runtime;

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

    let attach = cx.debug_bounds("launcher-attach-trigger").unwrap();
    let permission = cx.debug_bounds("launcher-permission").unwrap();
    assert!(permission.left() >= attach.right());
    assert_eq!(attach.center().y, permission.center().y);
    click(cx, "launcher-permission");
    assert!(cx.debug_bounds("launcher-agent-popover").is_none());
    click(cx, "launcher-permission-1");
    assert!(cx.debug_bounds("launcher-permission-1").is_none());
    assert!(launcher.read_with(cx, |l, _| l.pages.values().any(|p| {
        p.permission
            .as_ref()
            .is_some_and(|(owner, value)| owner.runtime == "codex" && value == "plan")
    })));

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
    assert_eq!(
        codex_route.mode, None,
        "permissions are not global preferences"
    );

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
    assert!(launcher.read_with(cx, |l, _| l.pages.values().all(|p| p.permission.is_none())));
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
    let downloads_row_sel: &'static str =
        Box::leak(format!("place-local-folder:{}", downloads.display()).into_boxed_str());
    let repo_caret_sel: &'static str =
        Box::leak(format!("place-local-caret:{}", repo.display()).into_boxed_str());
    let sub_rust_sel: &'static str =
        Box::leak(format!("place-local-folder:{}", sub_rust.display()).into_boxed_str());
    let sub_electron_sel: &'static str =
        Box::leak(format!("place-local-folder:{}", sub_electron.display()).into_boxed_str());

    let repo_row = cx
        .debug_bounds(repo_row_sel)
        .expect("registered folder renders under This Mac");
    assert!(
        cx.debug_bounds(downloads_row_sel).is_some(),
        "second registered folder renders flat under This Mac"
    );
    assert!(
        cx.debug_bounds(sub_rust_sel).is_none() && cx.debug_bounds(sub_electron_sel).is_none(),
        "unregistered subfolders never appear in the place menu"
    );

    // 3. Hovering a registered folder reveals no expand caret and never expands subfolders.
    cx.simulate_mouse_move(repo_row.center(), None, Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds(repo_caret_sel).is_none(),
        "registered folders must not offer an inline expand caret"
    );
    assert!(
        cx.debug_bounds(sub_rust_sel).is_none() && cx.debug_bounds(sub_electron_sel).is_none(),
        "subdirectories cannot be expanded or selected from the menu"
    );

    // 4. Clicking a registered folder selects it directly, closes the menu, and
    //    never renders clickable nested breadcrumb segments.
    cx.simulate_click(repo_row.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("launcher-folder-menu").is_none());
    workbench.read_with(cx, |w, _| {
        assert_eq!(w.tab_root(tab).map(PathBuf::as_path), Some(repo.as_path()));
    });
    assert!(
        cx.debug_bounds("launcher-place-up-0").is_none(),
        "flat registered folders do not expose nested ancestor breadcrumbs"
    );

    // 5. Reopening the menu still keeps unregistered subfolders hidden; Escape dismisses cleanly.
    let trigger = cx.debug_bounds("launcher-folder").unwrap();
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds(repo_row_sel).is_some());
    assert!(cx.debug_bounds(sub_rust_sel).is_none());
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(
        cx.debug_bounds("launcher-folder-menu").is_none(),
        "Escape dismisses the place menu"
    );

    // 6. Explicitly registering a subfolder via `Add folder…` adds it directly
    //    as its own selectable entry without collapsing it into its ancestor.
    launcher.update_in(cx, |l, window, cx| {
        l.select_local_place(
            LauncherSlot::of(0, Some(tab)),
            0,
            Some(tab),
            sub_rust.clone(),
            true,
            window,
            cx,
        );
    });
    draw(cx);
    let recent_paths: Vec<PathBuf> = prefs.read_with(cx, |p, _| {
        p.state
            .recent_projects
            .iter()
            .map(|r| r.path.clone())
            .collect()
    });
    assert!(
        recent_paths.contains(&sub_rust) && recent_paths.contains(&repo),
        "explicitly adding a subfolder registers it directly alongside its ancestor"
    );
    let trigger = cx.debug_bounds("launcher-folder").unwrap();
    cx.simulate_click(trigger.center(), Modifiers::none());
    draw(cx);
    assert!(
        cx.debug_bounds(sub_rust_sel).is_some() && cx.debug_bounds(repo_row_sel).is_some(),
        "both explicitly registered folders appear flat under This Mac"
    );
    assert!(
        cx.debug_bounds(sub_electron_sel).is_none(),
        "unregistered sibling subfolders still never appear"
    );

    // 7. Clicking This Mac returns to the whole machine (home directory).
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
    use crate::features::cloud::agent_compute::{built_in_agent, testing};
    use crate::ui::form_input::PastedFiles;
    use gpui::{Image, ImageFormat};

    crate::localization::set_current("en");
    let (workbench, launcher, cx) = compose(cx);
    cx.update(|window, _| window.activate_window());

    let computer = testing::computer(true, &[]);
    cx.update(|_, cx| {
        let store = crate::features::cloud::global_computer_agents(cx);
        testing::install(&store, &computer, cx);
    });

    let cloud_root = ConnectionTarget::cloud_tab_root("project-a");
    workbench.update(cx, |w, _| w.set_global_tabs(true));
    launcher.update(cx, |l, cx| {
        l.show_local(crate::platform::paths::home_dir(), cx);
        l.open_cloud_project_for_test("project-a");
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

    // Wait for the background submit to reach the cloud computer’s Server.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while computer.host.turns.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let turns = computer.host.turns.lock().unwrap();
    assert_eq!(
        *turns,
        vec![(built_in_agent(), "Explain this chart".to_owned())],
        "expected built-in Agent turn on Cloud Computer Host"
    );
    assert_eq!(*computer.host.turn_images.lock().unwrap(), vec![1]);
}

#[gpui::test]
fn l1_launcher_cloud_allows_image_only_submit_without_text(cx: &mut TestAppContext) {
    use crate::features::cloud::agent_compute::{built_in_agent, testing};
    use crate::ui::form_input::PastedFiles;
    use gpui::{Image, ImageFormat};

    crate::localization::set_current("en");
    let (workbench, launcher, cx) = compose(cx);
    cx.update(|window, _| window.activate_window());

    let computer = testing::computer(true, &[]);
    cx.update(|_, cx| {
        let store = crate::features::cloud::global_computer_agents(cx);
        testing::install(&store, &computer, cx);
    });

    let cloud_root = ConnectionTarget::cloud_tab_root("project-b");
    workbench.update(cx, |w, _| w.set_global_tabs(true));
    launcher.update(cx, |l, cx| {
        l.show_local(crate::platform::paths::home_dir(), cx);
        l.open_cloud_project_for_test("project-b");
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

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while computer.host.turns.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(
        *computer.host.turns.lock().unwrap(),
        vec![(built_in_agent(), String::new())]
    );
    assert_eq!(*computer.host.turn_images.lock().unwrap(), vec![1]);
}

#[gpui::test]
fn reopening_a_cloud_computer_cli_card_shows_it_at_once_and_wakes_nothing(cx: &mut TestAppContext) {
    use crate::agent::contract::runtime::Runtime;
    use crate::features::cloud::agent_compute::testing;
    use std::sync::atomic::Ordering;

    let (workbench, launcher, cx) = compose(cx);
    let computer = testing::computer(false, &["codex"]);
    cx.update(|_, cx| {
        let store = crate::features::cloud::global_computer_agents(cx);
        testing::install(&store, &computer, cx);
    });
    let cloud_root = ConnectionTarget::cloud_tab_root("proj-bondi");
    workbench.update(cx, |w, _| w.set_global_tabs(true));
    launcher.update(cx, |l, cx| {
        l.open_cloud_project_for_test("proj-bondi");
        cx.notify();
    });

    // A legacy card keeps its ID. Missing history must not start a fresh
    // Codex chat or provision a computer.
    let retained_in = RetainedItem::Chat {
        runtime: Runtime::from_static("codex").to_provider_id(),
        thread: Some("byo-session-e2e".into()),
        runtime_id: Some("codex".into()),
    };
    let opened = workbench.update_in(cx, |w, window, cx| {
        w.open_retained(cloud_root.clone(), retained_in, window, cx)
    });
    assert!(opened.is_some(), "the card reopens at once");
    cx.run_until_parked();

    let tabs = workbench.read_with(cx, |w, cx| w.global_tabs(cx));
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].icon_key.as_deref(), Some("codex"));
    let Some(RetainedItem::Chat {
        runtime_id, thread, ..
    }) = tabs[0].retained.clone()
    else {
        panic!("a chat: {:?}", tabs[0].retained);
    };
    assert_eq!(runtime_id.as_deref(), Some("codex"));
    assert_eq!(thread.as_deref(), Some("byo-session-e2e"));
    // A read of the owner's records is allowed. Waking the computer isn't.
    assert_eq!(computer.cloud.opened.load(Ordering::SeqCst), 0);
}

#[test]
fn conversation_locations_use_the_target_computers_path_syntax() {
    use super::location::display_segments;
    for (path, cloud, expected) in [
        ("~", false, ""),
        ("/Users/li", false, ""),
        ("/home/li/code/puppyone", false, "code › puppyone"),
        ("/Volumes/T7/raw", false, "T7 › raw"),
        (r"C:\Users\li\Documents\site", false, "Documents › site"),
        (r"D:\work\site", false, "D: › work › site"),
        ("~/code/clients/acme/site", false, "… › acme › site"),
        ("/workspace", true, ""),
        ("/workspace/app", true, "app"),
        ("/workspace/app", false, "workspace › app"),
    ] {
        assert_eq!(
            display_segments(path, cloud).join(" › "),
            expected,
            "{path}"
        );
    }
}

#[test]
fn local_launcher_distinguishes_server_inventory_from_legacy_and_missing_installations() {
    use crate::agent::contract::session_port::{AgentAvailability, AgentListing, MachineCapabilities};
    let mut caps = MachineCapabilities::local(vec![], true, true);
    assert!(local_catalog::chat_rows(&caps).is_none());
    caps.agent_list = Some(vec![]);
    assert!(local_catalog::chat_rows(&caps).unwrap().is_empty());
    caps.agent_list = Some(vec![
        AgentListing {
            id: agents::BUILT_IN_AGENT_ID.into(),
            display_name: "From the Host".into(),
            icon_key: None,
            availability: AgentAvailability::Detected,
            can_sign_in: false,
        },
        AgentListing {
            id: "codex".into(),
            display_name: "Missing".into(),
            icon_key: None,
            availability: AgentAvailability::NotInstalled,
            can_sign_in: false,
        },
    ]);
    let rows = local_catalog::chat_rows(&caps).unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].bundled());
    assert_eq!(rows[0].label, "From the Host");
    assert!(rows[0].executable.as_os_str().is_empty());
}

#[gpui::test]
fn computer_picker_in_launcher_pins_apps_independently_of_human_folders(
    cx: &mut TestAppContext,
) {
    use crate::features::{cloud::account, flags, computers};
    let (workbench, launcher, cx) = compose(cx);
    let root = tempfile::tempdir().unwrap();
    launcher.update(cx, |l, cx| l.show_local(root.path().to_owned(), cx));
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    draw(cx);
    let input = launcher.read_with(cx, |l, _| l.tab_input(tab)).unwrap();
    cx.update(|window, cx| {
        window.activate_window();
        input.focus_handle(cx).focus(window, cx);
    });
    draw(cx);
    let bounds = cx.debug_bounds("launcher-composer-input").unwrap();
    let attach = cx.debug_bounds("launcher-attach-trigger").unwrap();
    cx.simulate_click(attach.center(), gpui::Modifiers::default());
    draw(cx);
    assert!(cx.did_prompt_for_paths());
    assert!(cx.debug_bounds("computer-picker").is_none());
    cx.simulate_path_prompt_response(|p| {
        assert!(p.multiple && p.files && !p.directories);
        None
    });
    draw(cx);
    cx.simulate_input("@");
    draw(cx);
    draw(cx);
    assert_eq!(input.read_with(cx, |i, cx| i.current_text(cx)), "@");
    assert!(cx.debug_bounds("computer-empty").is_some());
    assert_eq!(cx.debug_bounds("launcher-composer-input"), Some(bounds));

    cx.update(|_,cx| {
        let (broker,browser) = po_client::cloud_access::account::account_fixture();
        account::install_fixture(broker,browser,cx);
        flags::open_personal_computers_rollout(cx);
        let catalog = serde_json::json!({"devices":[
            {"id":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","name":"Studio PC","online":true,"state":"active",
            "folders":[{"id":"11111111-1111-4111-8111-111111111111","name":"Project","state":"active","revision":7,
            "capabilities":["folder.read","folder.write","folder.shell"]}]},
            {"id":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","name":"Laptop","online":true,"state":"active","client_disabled":["apps"],
            "folders":[{"id":"22222222-2222-4222-8222-222222222222","name":"Home","state":"active","is_home":true,
            "capabilities":["folder.read","folder.write","folder.shell"]}]}
        ]});
        let pool = computers::account_connections(cx).unwrap();
        computers::global(cx).update(cx, |h,cx| {
            h.install_fixture(&catalog,"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",cx);
            h.install(pool,h.devices().to_vec(),cx);
        });
    });
    draw(cx);
    assert!(cx.debug_bounds("computer-disabled").is_none());
    let panel = cx.debug_bounds("computer-picker").unwrap();
    assert!(panel.size.width <= gpui::px(300.) && panel.size.height <= gpui::px(208.));
    assert!(cx.debug_bounds("select-computer-0").is_none());
    // A computer without Apps still supports human file attachments.
    cx.simulate_keystrokes("down enter");
    draw(cx);
    assert!(cx.debug_bounds("chat-computer").is_none());
    assert!(cx.debug_bounds("browse-computer-0").is_some());
    assert!(cx.debug_bounds("select-computer-0").is_none());
    let back = cx.debug_bounds("computer-back").unwrap();
    cx.simulate_click(back.center(), gpui::Modifiers::default());
    draw(cx);
    let pc = cx.debug_bounds("computer-peer-0").unwrap();
    cx.simulate_click(pc.center(), gpui::Modifiers::default());
    draw(cx);
    assert!(cx.debug_bounds("select-computer-1").is_none());
    assert!(cx.debug_bounds("computer-picker").is_none());
    assert!(cx.debug_bounds("chat-computer").is_some());
    let remove = cx.debug_bounds("remove-chat-computer").unwrap();
    cx.simulate_click(remove.center(), gpui::Modifiers::default());
    draw(cx);
    assert!(cx.debug_bounds("chat-computer").is_none());
    assert!(
        input
            .read_with(cx, |i, cx| i.current_text(cx))
            .trim()
            .is_empty()
    );
    cx.simulate_input("@");
    draw(cx);
    let pc = cx.debug_bounds("computer-peer-0").unwrap();
    cx.simulate_click(pc.center(), gpui::Modifiers::default());
    draw(cx);
    let file = root.path().join("sales.csv");
    std::fs::write(&file, "sales\n42").unwrap();
    let add = cx.debug_bounds("launcher-attach-trigger").unwrap();
    cx.simulate_click(add.center(), gpui::Modifiers::default());
    draw(cx);
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![file]));
    cx.run_until_parked();
    draw(cx);
    draw(cx);
    assert!(cx.debug_bounds("chat-computer").is_some());
    let remove = cx.debug_bounds("remove-token:@sales.csv").unwrap();
    cx.simulate_click(remove.center(), gpui::Modifiers::default());
    draw(cx);
    assert!(cx.debug_bounds("remove-token:@sales.csv").is_none());
    assert!(cx.debug_bounds("chat-computer").is_some());
    let text = input.read_with(cx, |i, cx| i.current_text(cx));
    assert_eq!(text.trim(), "");
    launcher.read_with(cx, |l, cx| {
        let state = &l.pages[&LauncherSlot::Tab(tab)].computer;
        assert_eq!(state.resolve(&text, &[], cx).unwrap()[0].alias, "Studio-PC");
        assert!(
            crate::features::chat_session::computers::DraftComputer::default()
                .resolve("@Studio-PC", &[], cx)
                .is_err()
        );
    });
    cx.update(|_, cx| {
        computers::global(cx).update(cx, |h, cx| {
            let mut peers = h.devices().to_vec();
            peers[0].folders[0].revision += 1;
            h.install(h.servers().unwrap(), peers, cx);
        })
    });
    // A human folder revision cannot alter the Apps selection. Revoking
    // Apps itself must invalidate it even while the folder is still readable.
    launcher.read_with(cx, |l, cx| {
        let state = &l.pages[&LauncherSlot::Tab(tab)].computer;
        assert_eq!(state.resolve(&text, &[], cx).unwrap()[0].alias, "Studio-PC");
    });
    cx.update(|_, cx| {
        computers::global(cx).update(cx, |h, cx| {
            let mut peers = h.devices().to_vec();
            peers[0].client_disabled.push("apps".into());
            h.install(h.servers().unwrap(), peers, cx);
        })
    });
    launcher.read_with(cx, |l, cx| {
        assert!(
            l.pages[&LauncherSlot::Tab(tab)]
                .computer
                .resolve(&text, &[], cx)
                .is_err()
        );
    });
}

#[gpui::test]
fn computer_picker_in_launcher_attaches_one_file_from_home_without_shell(cx: &mut TestAppContext) {
    use crate::features::chat_session::SeededAttachment;
    use crate::features::{cloud::account, flags, computers};
    use po_client::server_access::connections::ServerConnections;
    use po_server_runtime::testing;
    let (workbench, launcher, cx) = compose(cx);
    let source = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    std::fs::write(source.path().join("note.txt"), b"from home").unwrap();
    let peer = testing::fake(crate::platform::paths::canonical_user_path(source.path()).unwrap());
    launcher.update(cx, |l, cx| l.show_local(root.path().to_owned(), cx));
    let tab = workbench
        .update(cx, |w, cx| w.new_launcher_tab(0, cx))
        .unwrap();
    cx.update(|_, cx| {
        let (broker, browser) = po_client::cloud_access::account::account_fixture();
        po_client::cloud_access::account::sign_in_again(&broker, testing::ACCOUNT);
        account::install_fixture(broker, browser, cx);
        flags::open_personal_computers_rollout(cx);
        let data = serde_json::json!({"devices":[
            {"id":testing::DEVICE,"name":"CNM","platform":"win32","online":true,"state":"active",
            "folders":[{"id":testing::FOLDER,"name":"Home","state":"active","revision":3,
                "is_home":true,"capabilities":["folder.read"]}]},
            {"id":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","name":"Unavailable","platform":"linux",
            "online":false,"state":"active","folders":[]}
        ]});
        computers::global(cx).update(cx, |h, cx| {
            h.install_fixture(&data, "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", cx);
            h.install(ServerConnections::new(peer.clone()), h.devices().to_vec(), cx);
        });
    });
    draw(cx);
    let input = launcher.read_with(cx, |l, _| l.tab_input(tab)).unwrap();
    cx.update(|window, cx| {
        window.activate_window();
        input.focus_handle(cx).focus(window, cx);
    });
    draw(cx);
    cx.simulate_input("@");
    for selector in ["computer-folders-0", "browse-computer-1", "computer-file-0"] {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            cx.run_until_parked();
            draw(cx);
            if let Some(bounds) = cx.debug_bounds(selector) {
                if selector == "computer-folders-0" {
                    assert!(cx.debug_bounds("computer-disabled").is_some());
                    cx.simulate_keystrokes("right");
                } else if selector == "computer-file-0" {
                    cx.simulate_keystrokes("enter");
                } else {
                    cx.simulate_click(bounds.center(), gpui::Modifiers::default());
                }
                break;
            }
            assert!(std::time::Instant::now() < end, "missing {selector}");
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
    }
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        draw(cx);
        let ready = launcher.read_with(cx, |l, cx| {
            let slot = LauncherSlot::Tab(tab);
            let sub = l.build_seeded_submission(slot, cx);
            if sub.attachments.is_empty() {
                return false;
            }
            assert!(
                matches!(&sub.attachments[..],[SeededAttachment::InlineFile{name,bytes,..}]
                if name=="note.txt" && bytes.as_slice()==b"from home")
            );
            assert!(sub.text.contains("@note.txt"));
            assert!(
                l.pages[&slot]
                    .computer
                    .resolve(&sub.text, &[], cx)
                    .unwrap()
                    .is_empty()
            );
            true
        });
        if ready {
            break;
        }
        assert!(std::time::Instant::now() < end, "file never staged");
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
}
