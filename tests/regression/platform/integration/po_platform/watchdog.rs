use super::*;

#[test]
fn a_gap_longer_than_the_bar_is_one_stall_reported_when_it_ends() {
    let mut open = None;
    assert_eq!(observe(0, 1_000, &mut open), None);
    assert_eq!(observe(1_000, 1_100, &mut open), None);
    assert!(open.is_none());
    // Foreground stops beating at 1_000.
    assert_eq!(observe(1_000, 1_400, &mut open), None);
    assert_eq!(open, Some(1_000));
    assert_eq!(observe(1_000, 2_000, &mut open), None);
    // It beats again at 2_100: one stall of 1_100 ms.
    assert_eq!(observe(2_100, 2_150, &mut open), Some(1_100));
    assert_eq!(observe(2_200, 2_250, &mut open), None);
}

#[test]
fn a_panicking_worker_reports_instead_of_unwinding() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("diagnostics/main-thread-stalls.jsonl");
    *LOG_OVERRIDE.lock().unwrap() = Some(log.clone());
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = spawn_contained(
        "test-worker",
        || panic!("parse failed"),
        move |m| tx.send(m).unwrap(),
    );
    assert!(handle.join().is_ok());
    assert_eq!(rx.recv().unwrap(), "parse failed");
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("worker-panic"));
    *LOG_OVERRIDE.lock().unwrap() = None;
}
