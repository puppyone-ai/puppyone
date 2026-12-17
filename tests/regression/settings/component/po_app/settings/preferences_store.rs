use super::*;
use core::prelude::v1::test;
fn flush(
    store: &Entity<PreferencesStore>,
    cx: &mut TestAppContext,
) -> std::sync::mpsc::Receiver<Result<(), String>> {
    let task = store.update(cx, |s, cx| s.flush(cx));
    let (send, receive) = std::sync::mpsc::channel();
    cx.executor()
        .spawn(async move {
            let _ = send.send(task.await);
        })
        .detach();
    receive
}
#[gpui::test]
fn durable_acknowledgements_wait_for_the_requested_revision_and_survive_later_edits(
    cx: &mut TestAppContext,
) {
    let (tx, rx) = std::sync::mpsc::channel();
    let store = cx.new(|_| PreferencesStore {
        writer: Some(tx),
        ..PreferencesStore::memory()
    });
    store.update(cx, |s, cx| s.change(|p| p.dark = false, cx));
    let first_write = rx.try_recv().unwrap();
    let first = flush(&store, cx);
    store.update(cx, |s, cx| s.change(|p| p.locale = "zh-Hans".into(), cx));
    let second = flush(&store, cx);
    cx.run_until_parked();
    assert!(first.try_recv().is_err());
    assert!(second.try_recv().is_err());
    store.update(cx, |s, cx| {
        s.receive(Event::Saved(first_write.revision, Ok(())), cx)
    });
    cx.run_until_parked();
    assert_eq!(first.try_recv().unwrap(), Ok(()));
    assert!(
        second.try_recv().is_err(),
        "an earlier write acknowledged a later revision"
    );
    let second_write = rx.try_recv().unwrap();
    assert_eq!(second_write.value["locale"], "zh-Hans");
    store.update(cx, |s, cx| {
        s.receive(Event::Saved(second_write.revision, Ok(())), cx)
    });
    cx.run_until_parked();
    assert_eq!(second.try_recv().unwrap(), Ok(()));
}
#[gpui::test]
fn durable_acknowledgements_report_failure_retry_and_writer_shutdown(cx: &mut TestAppContext) {
    let (tx, rx) = std::sync::mpsc::channel();
    let store = cx.new(|_| PreferencesStore {
        writer: Some(tx),
        ..PreferencesStore::memory()
    });
    store.update(cx, |s, cx| s.change(|p| p.dark = false, cx));
    let write = rx.try_recv().unwrap();
    let first = flush(&store, cx);
    store.update(cx, |s, cx| {
        s.receive(
            Event::Saved(write.revision, Err("disk unavailable".into())),
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(first.try_recv().unwrap(), Err("disk unavailable".into()));
    let retry = flush(&store, cx);
    let repeated = rx.try_recv().unwrap();
    assert_eq!(write.revision, repeated.revision);
    assert_eq!(write.value, repeated.value);
    store.update(cx, |s, cx| {
        s.receive(Event::Saved(repeated.revision, Ok(())), cx)
    });
    cx.run_until_parked();
    assert_eq!(retry.try_recv().unwrap(), Ok(()));
    drop(rx);
    store.update(cx, |s, cx| s.change(|p| p.dark = true, cx));
    let stopped = flush(&store, cx);
    cx.run_until_parked();
    assert!(stopped.try_recv().unwrap().is_err());
}
#[gpui::test]
fn a_closed_storage_event_channel_releases_inflight_waiters_and_cannot_accept_retries(
    cx: &mut TestAppContext,
) {
    let mut channels = None;
    let store = cx.new(|cx| {
        let (store, writes, events) = PreferencesStore::controlled(cx);
        channels = Some((writes, events));
        store
    });
    let (writes, events) = channels.unwrap();
    events.try_send(Event::Loaded(Ok(None))).unwrap();
    cx.run_until_parked();
    store.update(cx, |s, cx| s.change(|p| p.dark = false, cx));
    let result = flush(&store, cx);
    assert_eq!(writes.try_recv().unwrap().revision, 1);
    drop(events);
    cx.run_until_parked();
    assert!(result.try_recv().unwrap().is_err());
    let retry = flush(&store, cx);
    cx.run_until_parked();
    assert!(retry.try_recv().unwrap().is_err());
    assert!(
        writes.try_recv().is_err(),
        "a stopped storage worker accepted another write"
    );
    store.read_with(cx, |s, _| {
        assert!(!s.active);
        assert!(!s.drained());
        assert!(!s.state.dark);
    });
}
#[gpui::test]
fn preference_changes_coalesce_while_write_is_in_flight_and_quit_waits(cx: &mut TestAppContext) {
    let (tx, rx) = std::sync::mpsc::channel();
    let store = cx.new(|_| PreferencesStore {
        writer: Some(tx),
        ..PreferencesStore::memory()
    });
    store.update(cx, |s, cx| {
        s.change(|p| p.dark = false, cx);
        s.change(|p| p.locale = "zh-Hans".into(), cx);
        s.change(|p| p.project_switcher_rail = true, cx);
        assert!(!s.drained());
    });
    let first = rx.try_recv().unwrap();
    assert_eq!(first.revision, 1);
    assert!(rx.try_recv().is_err());
    store.update(cx, |s, cx| {
        s.receive(Event::Saved(first.revision, Ok(())), cx)
    });
    let latest = rx.try_recv().unwrap();
    assert_eq!(latest.revision, 3);
    assert_eq!(latest.value["locale"], "zh-Hans");
    assert_eq!(latest.value["project_switcher_rail"], true);
    store.update(cx, |s, cx| {
        s.receive(Event::Saved(latest.revision, Ok(())), cx);
        assert!(s.drained());
    });
}
#[gpui::test]
fn failed_preferences_keep_changes_and_retry_the_latest_revision(cx: &mut TestAppContext) {
    let (tx, rx) = std::sync::mpsc::channel();
    let store = cx.new(|_| PreferencesStore {
        writer: Some(tx),
        ..PreferencesStore::memory()
    });
    store.update(cx, |s, cx| s.change(|p| p.dark = false, cx));
    let first = rx.try_recv().unwrap();
    store.update(cx, |s, cx| {
        s.receive(
            Event::Saved(first.revision, Err("read-only profile".into())),
            cx,
        );
        assert!(!s.state.dark);
        assert!(!s.drained());
        s.retry(cx);
    });
    let retry = rx.try_recv().unwrap();
    assert_eq!(retry.revision, first.revision);
    assert_eq!(retry.value["dark"], false);
}
#[gpui::test]
fn a_slice_hears_only_changes_to_what_it_selects(cx: &mut TestAppContext) {
    struct Owner {
        heard: Vec<bool>,
    }
    let store = cx.new(|_| PreferencesStore::memory());
    let owner = cx.new(|cx| {
        observe_slice(
            &store,
            |s| s.state.sidebar_collapsed,
            |o: &mut Owner, collapsed, _| o.heard.push(*collapsed),
            cx,
        )
        .detach();
        Owner { heard: vec![] }
    });
    // Events arrive after each update, reading the state then.
    let change = |edit: fn(&mut Preferences), cx: &mut TestAppContext| {
        store.update(cx, |s, cx| s.change(edit, cx));
    };
    change(|p| p.sidebar_collapsed = true, cx);
    // Other fields are not heard.
    change(|p| p.locale = "zh-Hans".into(), cx);
    change(|p| p.explorer_width = Some(260.), cx);
    change(|p| p.sidebar_collapsed = false, cx);
    owner.read_with(cx, |o, _| assert_eq!(o.heard, vec![true, false]));
}
