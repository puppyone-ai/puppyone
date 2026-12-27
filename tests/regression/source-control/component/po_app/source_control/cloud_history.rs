use super::*;
use po_client::cloud_access::account::Error as AuthError;
use core::prelude::v1::test;

#[test]
fn cloud_commits_map_to_timeline_summaries() {
    let commit = Commit {
        id: "a".repeat(40),
        parents: vec!["b".repeat(40)],
        who: "agent".into(),
        message: "m".into(),
        changes: vec![model::Change {
            path: "x.md".into(),
            kind: ChangeKind::Deleted,
        }],
        changes_loaded: true,
        created_at: Some("2026-10-28T12:00:00Z".into()),
    };
    let mapped = summary(&commit);
    assert_eq!(mapped.author_name, "agent");
    assert_eq!(mapped.changes[0].status, Status::Deleted);
    assert_eq!(mapped.changes[0].additions, None);
    // The day is the local date of the Cloud time.
    let (y, m, d) = history::local_day(1_793_188_800);
    assert_eq!(
        mapped.created_at.as_deref(),
        Some(format!("{y:04}-{m:02}-{d:02}").as_str())
    );
    assert_eq!(
        summary(&Commit {
            created_at: None,
            ..commit
        })
        .created_at,
        None
    );
}

#[test]
fn relative_times_follow_the_cloud_formatter() {
    let now = 1_793_188_800; // 2026-10-28T12:00:00Z
    assert_eq!(relative_time("2026-10-28T11:59:30Z", now).unwrap(), "now");
    assert_eq!(
        relative_time("2026-10-28T11:55:00Z", now).unwrap(),
        "5 minutes ago"
    );
    assert_eq!(
        relative_time("2026-10-28T09:00:00Z", now).unwrap(),
        "3 hours ago"
    );
    assert_eq!(
        relative_time("2026-10-27T12:00:00Z", now).unwrap(),
        "yesterday"
    );
    assert_eq!(
        relative_time("2026-10-25T12:00:00Z", now).unwrap(),
        "3 days ago"
    );
    assert!(relative_time("nope", now).is_none());
}

fn id(n: u8) -> String {
    format!("{n:02x}").repeat(20)
}
fn commit_json(n: u8, parents: &[u8]) -> serde_json::Value {
    serde_json::json!({"commit_id": id(n),
            "parent_ids": parents.iter().map(|p| id(*p)).collect::<Vec<_>>(),
            "who": "agent", "message": format!("c{n}"), "changes_loaded": false,
            "created_at": "2026-10-28T10:00:00Z"})
}
/// A Cloud API that serves two pages and commit detail, counting reads.
fn responder(
    reads: Arc<std::sync::Mutex<Vec<String>>>,
) -> po_client::cloud_access::account::Responder {
    Arc::new(move |request| {
        let cursor = request
            .query
            .iter()
            .find(|(k, _)| k == "cursor")
            .map(|(_, v)| v.clone());
        reads.lock().unwrap().push(format!(
            "{}{}",
            request.path,
            cursor.as_deref().map_or(String::new(), |c| format!("?{c}"))
        ));
        let page = |commits: serde_json::Value, first: bool, next: Option<&str>| {
            serde_json::json!({"code": 0, "data": {
                    "project_id": "p1", "commits": commits, "head_commit_id": id(1),
                    "refs": if first { serde_json::json!([{"ref_name": "refs/heads/main",
                        "ref_type": "branch", "commit_id": id(1)}]) } else { serde_json::json!([]) },
                    "refs_included": first, "snapshot_id": "a".repeat(64),
                    "next_cursor": next, "has_more": next.is_some(), "total": 3,
                    "graph_health": "complete", "unreadable_commit_ids": []}})
        };
        Ok(match (request.path.as_str(), cursor.as_deref()) {
            ("/content/p1/commits", None) => page(
                serde_json::json!([commit_json(1, &[2]), commit_json(2, &[3])]),
                true,
                Some("n2"),
            ),
            ("/content/p1/commits", Some(_)) => {
                page(serde_json::json!([commit_json(3, &[])]), false, None)
            }
            ("/content/p1/commit-detail", _) => serde_json::json!({"data": {
                    "commit_id": id(1), "parent_ids": [id(2)], "who": "agent", "message": "c1",
                    "changes_loaded": true, "created_at": "2026-10-28T10:00:00Z",
                    "changes": [{"path": "a.md", "action": "add"}, {"path": "b.md", "op": "deleted"}]}}),
            _ => return Err(AuthError::Http(404)),
        })
    })
}
fn settle(cx: &mut gpui::TestAppContext, mut done: impl FnMut(&mut gpui::TestAppContext) -> bool) {
    let deadline = Instant::now() + std::time::Duration::from_secs(4);
    loop {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "the history read did not settle");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[gpui::test]
fn the_sidebar_pages_reads_detail_on_demand_and_shares_snapshots(cx: &mut gpui::TestAppContext) {
    cx.executor().allow_parking();
    let reads = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (broker, browser) =
        po_client::cloud_access::account::responding_account_fixture(responder(reads.clone()));
    cx.update(|cx| crate::features::cloud::account::install_fixture(broker, browser, cx));
    settle(cx, |cx| {
        cx.update(|cx| crate::features::cloud::account::has_account(cx))
    });
    let view = cx.new(CloudHistory::new);
    view.update(cx, |h, cx| assert!(h.open("p1", cx)));
    settle(cx, |cx| view.read_with(cx, |h, _| !h.loading));
    view.read_with(cx, |h, _| {
        assert_eq!(h.commits.len(), 2);
        // The head is selected; the list has summaries only.
        assert_eq!(h.selected.as_deref(), Some(id(1).as_str()));
        assert!(h.history.as_ref().unwrap().more());
        assert!(h.commits[0].changes.is_empty());
        assert_eq!(h.labels[&id(1)][0].name, "main");
    });
    // A rapid double click appends the cursor page once.
    view.update(cx, |h, cx| {
        h.load_more(cx);
        h.load_more(cx);
    });
    settle(cx, |cx| view.read_with(cx, |h, _| !h.loading_more));
    view.read_with(cx, |h, _| {
        assert_eq!(h.commits.len(), 3);
        assert!(!h.history.as_ref().unwrap().more());
    });
    // Opening a commit reads its paths, once.
    view.update(cx, |h, cx| h.open_commit(0, cx));
    view.read_with(cx, |h, _| assert_eq!(h.detail_state, Some(Detail::Loading)));
    settle(cx, |cx| {
        view.read_with(cx, |h, _| matches!(h.detail_state, Some(Detail::Ready(_))))
    });
    view.read_with(cx, |h, _| {
        let Some(Detail::Ready(commit)) = &h.detail_state else {
            unreachable!()
        };
        assert_eq!(commit.changes.len(), 2);
    });
    assert_eq!(
        *reads.lock().unwrap(),
        [
            "/content/p1/commits",
            "/content/p1/commits?n2",
            "/content/p1/commit-detail"
        ]
    );
    // Back returns to the list; another view paints the cached snapshot
    // at once and revalidates it.
    view.update(cx, |h, cx| h.back(cx));
    view.read_with(cx, |h, _| assert!(h.detail.is_none()));
    let other = cx.new(CloudHistory::new);
    other.update(cx, |h, cx| {
        assert!(h.open("p1", cx));
        assert_eq!(h.commits.len(), 2);
        assert!(!h.loading);
    });
    settle(cx, |cx| other.read_with(cx, |h, _| h.page.is_none()));
    assert_eq!(reads.lock().unwrap().len(), 4);
    // A hosted run's publication reads the first page again.
    view.update(cx, |h, cx| h.refresh_published(cx));
    settle(cx, |cx| {
        view.read_with(cx, |h, _| h.page.is_none() && !h.loading)
    });
    let first_pages = || {
        reads
            .lock()
            .unwrap()
            .iter()
            .filter(|r| *r == "/content/p1/commits")
            .count()
    };
    assert_eq!(first_pages(), 3);
    // File activity reads it again once it has been quiet for two
    // seconds, once for the whole burst.
    for _ in 0..5 {
        view.update(cx, |h, cx| h.file_activity(cx));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(500));
        cx.run_until_parked();
    }
    assert_eq!(first_pages(), 3);
    cx.executor().advance_clock(ACTIVITY_QUIET);
    settle(cx, |cx| {
        view.read_with(cx, |h, _| h.page.is_none() && !h.loading)
    });
    assert_eq!(first_pages(), 4);
    // The view belongs to its Project; closing drops everything.
    cx.update(|cx| {
        assert!(view.read(cx).matches(Some("p1"), cx));
        assert!(!view.read(cx).matches(Some("p2"), cx));
        assert!(!view.read(cx).matches(None, cx));
    });
    view.update(cx, |h, cx| {
        h.close(cx);
        assert!(!h.is_open());
        assert!(h.commits.is_empty());
    });
}

#[gpui::test]
fn the_list_and_detail_render_in_a_window(cx: &mut gpui::TestAppContext) {
    cx.executor().allow_parking();
    let reads = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (broker, browser) =
        po_client::cloud_access::account::responding_account_fixture(responder(reads));
    cx.update(|cx| crate::features::cloud::account::install_fixture(broker, browser, cx));
    settle(cx, |cx| {
        cx.update(|cx| crate::features::cloud::account::has_account(cx))
    });
    let (view, vcx) = cx.add_window_view(|_, cx| CloudHistory::new(cx));
    let draw = |vcx: &mut gpui::VisualTestContext| {
        vcx.update(|w, cx| {
            w.draw(cx).clear(cx);
        })
    };
    // Loading, then the list with its pagination footer.
    view.update(vcx, |h, cx| assert!(h.open("p1", cx)));
    draw(vcx);
    settle(vcx, |cx| view.read_with(cx, |h, _| !h.loading));
    draw(vcx);
    view.update(vcx, |h, cx| h.open_commit(0, cx));
    draw(vcx);
    settle(vcx, |cx| {
        view.read_with(cx, |h, _| matches!(h.detail_state, Some(Detail::Ready(_))))
    });
    draw(vcx);
    // A failed first page shows the notice with Try again.
    view.update(vcx, |h, cx| {
        h.back(cx);
        h.error = Some(false);
    });
    draw(vcx);
}

/// `selects graph commits and presents them with the canonical local
/// History hierarchy` and `uses native button-list semantics and keeps
/// ref-only rows non-interactive`: the page draws as lane-graph rows in a
/// "Commit history" list; each commit is a button with its lanes, its
/// inline refs (HEAD on the current head) and its counts; a ref outside
/// the page is a row that is not a button; choosing an older commit opens
/// its detail.
#[gpui::test]
fn the_page_draws_as_a_lane_graph_with_buttons_for_commits_only(cx: &mut gpui::TestAppContext) {
    check_graph(cx, false);
}

#[gpui::test]
fn afterglow_cloud_records_preserve_lane_markers_and_commit_identity(
    cx: &mut gpui::TestAppContext,
) {
    check_graph(cx, true);
}

fn check_graph(cx: &mut gpui::TestAppContext, custom: bool) {
    use gpui_kit::test::TestQueryExt as _;
    cx.executor().allow_parking();
    crate::localization::set_current("en");
    let responder: po_client::cloud_access::account::Responder = Arc::new(|request| {
        Ok(match request.path.as_str() {
            "/content/p1/commits" => serde_json::json!({"code": 0, "data": {
                    "project_id": "p1",
                    "commits": [commit_json(1, &[2]), commit_json(2, &[3])],
                    "head_commit_id": id(1),
                    "refs": [
                        {"ref_name": "refs/heads/main", "ref_type": "branch", "commit_id": id(1)},
                        {"ref_name": "refs/tags/v1", "ref_type": "tag", "commit_id": id(9)},
                    ],
                    "refs_included": true, "snapshot_id": "a".repeat(64),
                    "next_cursor": null, "has_more": false, "total": 2,
                    "graph_health": "complete", "unreadable_commit_ids": []}}),
            "/content/p1/commit-detail" => serde_json::json!({"data": {
                    "commit_id": id(2), "parent_ids": [id(3)], "who": "agent", "message": "c2",
                    "changes_loaded": true, "created_at": "2026-10-28T10:00:00Z",
                    "changes": [{"path": "a.md", "op": "deleted"}]}}),
            _ => return Err(AuthError::Http(404)),
        })
    });
    let (broker, browser) = po_client::cloud_access::account::responding_account_fixture(responder);
    cx.update(|cx| crate::features::cloud::account::install_fixture(broker, browser, cx));
    settle(cx, |cx| {
        cx.update(|cx| crate::features::cloud::account::has_account(cx))
    });
    let (view, vcx) = cx.add_window_view(|_, cx| CloudHistory::new(cx));
    let draw = |vcx: &mut gpui::VisualTestContext| {
        vcx.update(|w, cx| {
            w.draw(cx).clear(cx);
        })
    };
    view.update(vcx, |h, cx| assert!(h.open("p1", cx)));
    settle(vcx, |cx| {
        view.read_with(cx, |h, _| !h.loading && !h.graph.is_empty())
    });
    draw(vcx);
    if custom {
        view.update(vcx, |h, cx| {
            h.drawer_skin = Some(crate::features::ui_templates::afterglow_skin());
            cx.notify();
        });
        draw(vcx);
        assert!(vcx.debug_bounds("drawer-history-page").is_some());
        assert!(vcx.debug_bounds("drawer-history-record").is_some());
    }
    let rows = view.read_with(vcx, |h, _| h.graph.clone());
    assert_eq!(rows.len(), 3, "two commits and the tag outside the page");
    for (index, row) in rows.iter().enumerate() {
        let kind = if row.commit { "commit" } else { "ref" };
        let selector: &'static str =
            Box::leak(format!("cloud-history-row:{kind}:{}", row.id).into_boxed_str());
        assert!(vcx.debug_bounds(selector).is_some(), "{selector}");
        let lanes: &'static str =
            Box::leak(format!("cloud-history-lanes:{index}").into_boxed_str());
        assert!(
            vcx.debug_bounds(lanes).is_some(),
            "each row draws its lanes"
        );
    }
    let list = vcx.update(|w, _| w.find_all_by_role(gpui::Role::List));
    assert!(list.iter().any(|l| l.label() == Some("Commit history")));
    let buttons = vcx.update(|w, _| {
        w.find_all_by_role(gpui::Role::Button)
            .into_iter()
            .filter(|b| matches!(b.label(), Some("c1" | "c2")))
            .collect::<Vec<_>>()
    });
    assert_eq!(buttons.len(), 2, "commits are buttons, the ref row is not");
    let ref_buttons = vcx.update(|w, _| {
        w.find_all_by_role(gpui::Role::Button)
            .into_iter()
            .filter(|b| b.label() == Some("Update workspace"))
            .count()
    });
    assert_eq!(ref_buttons, 0, "a ref outside the page is not a button");
    assert!(vcx.debug_bounds("cloud-history-ref:HEAD").is_some());
    assert!(vcx.debug_bounds("cloud-history-ref:v1").is_some());
    assert!(vcx.debug_bounds("cloud-history-stat:+0-0").is_some());
    let older = vcx.update(|w, _| w.find_by_label("c2").bounds());
    vcx.simulate_click(older.center(), Modifiers::default());
    settle(vcx, |cx| {
        view.read_with(cx, |h, _| matches!(h.detail_state, Some(Detail::Ready(_))))
    });
    view.read_with(vcx, |h, _| {
        assert_eq!(h.detail.as_deref(), Some(id(2).as_str()));
        assert_eq!(h.selected.as_deref(), Some(id(2).as_str()));
    });
}

#[test]
fn flights_are_shared_released_and_settled_once() {
    let mut store: Store<u32> = Store::new();
    let mut next = 0;
    let cancel = std::cell::RefCell::new(None);
    let ready = |c: Cancellation| {
        *cancel.borrow_mut() = Some(c);
        Task::ready(Ok(7))
    };
    let a = store.acquire("ns\n", "ns\nk".into(), &mut next, ready);
    // A second view joins the same flight instead of reading again.
    let b = store.acquire("ns\n", "ns\nk".into(), &mut next, |_| {
        unreachable!("joined")
    });
    assert_eq!(a.id, b.id);
    store.release(&a.key, a.id);
    assert!(store.flights.contains_key("ns\nk"));
    store.release(&b.key, b.id);
    // The last view leaving cancels the unfinished read.
    assert!(store.flights.is_empty());
    assert!(cancel.borrow().as_ref().unwrap().check().is_err());
    // A settled flight becomes the snapshot the next view paints.
    let c = store.acquire("ns\n", "ns\nk".into(), &mut next, |_| Task::ready(Ok(9)));
    store.settle(&c.key, c.id, &Ok(9));
    let d = store.acquire("ns\n", "ns\nk".into(), &mut next, |_| Task::ready(Ok(10)));
    assert_eq!(d.cached, Some(9));
    // Another account clears snapshots and cancels the old flights.
    let e = store.acquire("other\n", "other\nk".into(), &mut next, |_| {
        Task::ready(Err(Failure::Auth(AuthError::Http(409))))
    });
    assert_eq!(e.cached, None);
    assert!(!store.flights.contains_key("ns\nk"));
    store.settle(&e.key, e.id, &Err(Failure::Auth(AuthError::Http(409))));
    assert!(Failure::Auth(AuthError::Http(409)).restarts());
}

#[test]
fn opaque_resource_keys_share_only_within_one_login() {
    let mut store: Store<u32> = Store::new();
    let mut next = 0;
    let key = "resource".to_owned();
    let first = store.acquire("one", key.clone(), &mut next, |_| Task::ready(Ok(7)));
    let cancel = store.flights[&key].cancel.clone();
    let shared = store.acquire("one", key.clone(), &mut next, |_| unreachable!("duplicate"));
    assert_eq!(first.id, shared.id);
    assert!(cancel.check().is_ok());
    let other = store.acquire("two", key.clone(), &mut next, |_| Task::ready(Ok(8)));
    assert!(cancel.check().is_err());
    assert_ne!(other.id, first.id);
    store.settle(&key, first.id, &Ok(7));
    assert!(store.cache.read(&key, Instant::now()).is_none());
    store.settle(&key, other.id, &Ok(8));
    assert_eq!(store.cache.read(&key, Instant::now()), Some((8, true)));
}
