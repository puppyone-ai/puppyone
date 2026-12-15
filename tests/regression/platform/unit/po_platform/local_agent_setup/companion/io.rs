use super::*;
use core::prelude::v1::test;
#[test]
fn unsupported_and_precancelled_scans_never_start_filesystem_work() {
    super::super::super::unit_tests::install_fixture_routes();
    let port = Port::default();
    let identities = super::super::identities();
    for platform in ["linux", "win32", "unsupported"] {
        let results = port.inspect(
            platform,
            &identities,
            &AtomicBool::new(false),
            Duration::from_secs(3),
            |_| panic!("no filesystem access"),
        );
        assert_eq!(results.len(), identities.len());
        assert!(
            results
                .iter()
                .all(|(_, status)| *status == Presence::Unsupported)
        );
    }
    let results = port.inspect(
        "darwin",
        &identities,
        &AtomicBool::new(true),
        Duration::from_secs(3),
        |_| panic!("cancelled before IO"),
    );
    assert!(
        results
            .iter()
            .all(|(_, status)| *status == Presence::Unknown)
    );
    assert_eq!(port.pending.load(Ordering::SeqCst), 0);
}
#[test]
fn timed_out_io_retains_both_slots_until_underlying_calls_finish() {
    super::super::super::unit_tests::install_fixture_routes();
    let port = Port::default();
    let identities = super::super::identities();
    let mut releases = vec![];
    let calls = Arc::new(AtomicUsize::new(0));
    for _ in 0..2 {
        let (tx, rx) = mpsc::channel();
        releases.push(tx);
        let calls = calls.clone();
        let result = port.inspect(
            "darwin",
            &identities,
            &AtomicBool::new(false),
            Duration::from_millis(5),
            move |signal| {
                calls.fetch_add(1, Ordering::SeqCst);
                rx.recv().unwrap();
                assert!(signal.load(Ordering::Relaxed));
                vec![("codex", Presence::Present)]
            },
        );
        assert!(
            result
                .iter()
                .all(|(_, status)| *status == Presence::Unknown)
        );
    }
    assert_eq!(port.pending.load(Ordering::SeqCst), 2);
    let result = port.inspect(
        "darwin",
        &identities,
        &AtomicBool::new(false),
        Duration::from_secs(3),
        |_| panic!("timed-out work still occupies capacity"),
    );
    assert!(
        result
            .iter()
            .all(|(_, status)| *status == Presence::Unknown)
    );
    for tx in releases {
        tx.send(()).unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while port.pending.load(Ordering::SeqCst) != 0 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        port.inspect(
            "darwin",
            &identities,
            &AtomicBool::new(false),
            Duration::from_secs(3),
            |_| vec![("codex", Presence::Present)]
        ),
        vec![("codex", Presence::Present)]
    );
}
#[test]
fn cancelling_an_active_call_returns_unknown_without_releasing_its_io_slot_early() {
    super::super::super::unit_tests::install_fixture_routes();
    let port = Arc::new(Port::default());
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_port = port.clone();
    let worker_cancel = cancel.clone();
    let (entered, ready) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let caller = std::thread::spawn(move || {
        worker_port.inspect(
            "darwin",
            &super::super::identities(),
            &worker_cancel,
            Duration::from_secs(10),
            move |signal| {
                entered.send(signal).unwrap();
                gate.recv().unwrap();
                vec![("codex", Presence::Present)]
            },
        )
    });
    let signal = ready.recv_timeout(Duration::from_secs(3)).unwrap();
    cancel.store(true, Ordering::SeqCst);
    assert!(
        caller
            .join()
            .unwrap()
            .iter()
            .all(|(_, status)| *status == Presence::Unknown)
    );
    assert!(signal.load(Ordering::Relaxed));
    assert_eq!(port.pending.load(Ordering::SeqCst), 1);
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while port.pending.load(Ordering::SeqCst) != 0 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
}
