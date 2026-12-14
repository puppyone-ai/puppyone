use super::*;
use std::sync::{atomic::AtomicU8, mpsc};
fn listener(generation: u64) -> (Listener, mpsc::Receiver<super::super::Signal>) {
    let (sender, receiver) = mpsc::channel();
    (
        Listener {
            wake: Wake {
                generation,
                pending: Arc::new(AtomicU8::new(0)),
                sender,
            },
            noise: |p| p.ends_with(".lock"),
            pending: false,
        },
        receiver,
    )
}
#[test]
fn native_directory_leases_share_a_handle_and_last_drop_closes_it_before_arc_retirement() {
    let root = tempfile::tempdir().unwrap();
    let target = Target {
        path: root.path().canonicalize().unwrap(),
        recursive: false,
    };
    let first = subscribe(target.clone(), listener(1).0).unwrap();
    let second = subscribe(target.clone(), listener(2).0).unwrap();
    assert!(Arc::ptr_eq(&first.native, &second.native));
    let observed = first.native.clone();
    drop(first);
    assert!(observed.watcher.lock().unwrap().is_some());
    assert_eq!(observed.listeners.lock().unwrap().entries.len(), 1);
    drop(second);
    assert!(
        observed.watcher.lock().unwrap().is_none(),
        "do not defer OS cleanup to the callback thread's last Arc"
    );
    let next = subscribe(target, listener(3).0).unwrap();
    assert!(!Arc::ptr_eq(&observed, &next.native));
    assert!(next.native.watcher.lock().unwrap().is_some());
}
#[test]
fn a_failed_shared_handle_wakes_all_owners_and_is_never_reused_or_removed_by_old_cleanup() {
    let root = tempfile::tempdir().unwrap();
    let target = Target {
        path: root.path().canonicalize().unwrap(),
        recursive: false,
    };
    let (a, events_a) = listener(1);
    let (b, events_b) = listener(2);
    let first = subscribe(target.clone(), a).unwrap();
    let second = subscribe(target.clone(), b).unwrap();
    first
        .native
        .event(Err(notify::Error::generic("injected watcher failure")));
    for events in [events_a, events_b] {
        let super::super::Signal::Wake(_, pending) = events
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
        else {
            panic!("expected a rearm wake")
        };
        assert_ne!(pending.load(Ordering::Acquire) & REARM, 0);
    }
    let replacement = subscribe(target.clone(), listener(3).0).unwrap();
    assert!(!Arc::ptr_eq(&first.native, &replacement.native));
    drop(first);
    drop(second);
    let later = subscribe(target, listener(4).0).unwrap();
    assert!(
        Arc::ptr_eq(&replacement.native, &later.native),
        "old cleanup removed the replacement"
    );
}

#[test]
fn reconciliation_replaces_a_silent_shared_handle_while_other_owners_still_hold_it() {
    use super::super::{RECONCILE, Worker, identity};
    use std::time::Instant;
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    crate::platform::git::git(
        &root,
        &["init", "-q", "-b", "main"],
        None,
        &AtomicBool::new(false),
    )
    .unwrap();
    let target = Target {
        path: root.join(".git"),
        recursive: false,
    };
    let (other, events) = listener(99);
    let retained = subscribe(target.clone(), other).unwrap();
    let (sender, _receiver) = mpsc::channel();
    let now = Instant::now();
    let mut worker = Worker::new(
        root.clone(),
        |_| false,
        sender,
        Arc::new(arm),
        Arc::new(identity),
        now,
    );
    worker.install(now);
    worker.last = worker.read();
    let count = retained.native.listeners.lock().unwrap().entries.len();
    assert_eq!(count, 2);
    // No queued OS notification is consumed: this path must repair a
    // silently dead shared stream through metadata reconciliation alone.
    std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/renamed\n").unwrap();
    worker.tick(now + RECONCILE, &|| {});
    assert!(retained.native.failed.load(Ordering::Acquire));
    assert!(
        events
            .recv_timeout(std::time::Duration::from_secs(5))
            .is_ok()
    );
    let replacement = subscribe(target, listener(100).0).unwrap();
    assert!(!Arc::ptr_eq(&retained.native, &replacement.native));
    assert_eq!(
        replacement.native.listeners.lock().unwrap().entries.len(),
        2
    );
    drop(retained);
    assert!(replacement.native.watcher.lock().unwrap().is_some());
}

#[test]
fn access_only_notifications_do_not_wake_metadata_listeners() {
    let root = tempfile::tempdir().unwrap();
    let target = Target {
        path: root.path().canonicalize().unwrap(),
        recursive: false,
    };
    let (sub, events) = listener(1);
    let lease = subscribe(target.clone(), sub).unwrap();
    lease.native.event(Ok(notify::Event {
        kind: notify::EventKind::Access(notify::event::AccessKind::Open(
            notify::event::AccessMode::Any,
        )),
        paths: vec![target.path.join("HEAD")],
        attrs: Default::default(),
    }));
    assert!(events.try_recv().is_err());
    lease.native.event(Ok(notify::Event {
        kind: notify::EventKind::Modify(notify::event::ModifyKind::Data(
            notify::event::DataChange::Content,
        )),
        paths: vec![target.path.join("HEAD")],
        attrs: Default::default(),
    }));
    assert!(
        events
            .recv_timeout(std::time::Duration::from_secs(5))
            .is_ok()
    );
}
