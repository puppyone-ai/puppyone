#[path = "admission_tests.rs"]
mod admission_tests;
use super::*;
use core::prelude::v1::test;

#[gpui::test]
fn a_sqlite_file_lists_tables_and_pages_rows(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.sqlite");
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute_batch("CREATE TABLE t(a, b); INSERT INTO t VALUES (1, 'x'), (2, NULL);")
        .unwrap();
    drop(c);
    let ws = crate::workspace::Workspace::open(dir.path()).unwrap();
    let resource = ws.resource(std::path::Path::new("app.sqlite")).unwrap();
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut view = DatabaseView::new(Some(resource), false, Scale::default());
        view.reload(cx);
        view
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while view.read_with(cx, |v, _| v.page.is_none() && v.failure.is_none()) {
        cx.run_until_parked();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    view.read_with(cx, |v, _| {
        assert_eq!(v.objects.as_ref().unwrap().len(), 1);
        let page = v.page.as_ref().unwrap();
        assert_eq!(page.rows.len(), 2);
        assert_eq!(page.rows[1][1].kind, CellKind::Null);
        assert_eq!(cell_text(&page.rows[1][1]), ("NULL".into(), true));
    });
}

#[gpui::test]
fn next_pages_continue_on_their_snapshot_and_restart_on_a_new_one(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rows.db");
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute_batch("CREATE VIEW v AS SELECT 1; CREATE TABLE t(a INTEGER PRIMARY KEY, b);")
        .unwrap();
    for i in 0..120 {
        c.execute("INSERT INTO t(b) VALUES (?1)", [i]).unwrap();
    }
    drop(c);
    let ws = crate::workspace::Workspace::open(dir.path()).unwrap();
    let resource = ws.resource(std::path::Path::new("rows.db")).unwrap();
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut view = DatabaseView::new(Some(resource), false, Scale::default());
        view.reload(cx);
        view
    });
    let settle = |cx: &mut VisualTestContext| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while view.read_with(cx, |v, _| v.busy) {
            cx.run_until_parked();
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    settle(cx);
    let table = view.read_with(cx, |v, _| {
        let objects = v.objects.as_ref().unwrap();
        assert_eq!(objects.len(), 2);
        // The view stays listed but cannot be read; the table opens.
        assert!(
            objects
                .iter()
                .any(|o| o.name == "v" && o.unreadable.is_some())
        );
        v.selected.unwrap()
    });
    view.update(cx, |v, cx| v.read(table, 0, true, cx));
    settle(cx);
    view.read_with(cx, |v, _| {
        let page = v.page.as_ref().unwrap();
        assert_eq!((page.offset, page.rows.len()), (50, 50));
        assert!(!v.restarted);
    });
    // The session slept: the next page starts over and says so.
    view.update(cx, |v, cx| {
        v.session = None;
        v.read(table, 0, true, cx);
    });
    settle(cx);
    view.update(cx, |v, cx| {
        assert_eq!(v.page.as_ref().unwrap().offset, 0);
        assert!(v.restarted);
        v.tab = Tab::Schema;
        cx.notify();
    });
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
}
