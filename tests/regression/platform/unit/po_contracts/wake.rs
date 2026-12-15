use super::*;
#[test]
fn an_earlier_document_deadline_preempts_a_later_window_timer() {
    let (wake, rx) = Wake::channel();
    wake.after(Duration::from_secs(10));
    let start = Instant::now();
    wake.after(Duration::from_millis(5));
    wake.after(Duration::from_secs(10));
    let deadline = start + Duration::from_secs(2);
    while rx.try_recv().is_err() {
        assert!(Instant::now() < deadline, "an earlier deadline was lost");
        std::thread::sleep(Duration::from_millis(1));
    }
}
