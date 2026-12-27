use super::*;

#[test]
fn receive_rate_is_measured_and_loss_recovers_without_a_ui_writeback() {
    let mut stats = ReceiveWindow::default();
    let t = Instant::now();
    let second = Duration::from_secs(1);
    let reports = SenderReports::default();
    reports.receive(
        br#"{"t":"s","br":4000,"fps":20,"loss":3,"encode_us":1200}"#,
        t,
    );
    for i in 0..99 {
        stats.packet(1000, u16::from(i == 1));
    }
    stats.decoded(Duration::from_millis(4));
    stats.decoded(Duration::from_millis(6));
    let result = stats.finish(&reports, t + second, second);
    assert_eq!(result.bitrate_kbps, 4000);
    assert_eq!(result.received_kbps, 792);
    assert_eq!((result.loss_permille, result.encoder_fps), (10, 20));
    assert_eq!(
        (result.decoded_fps, result.decode_us, result.encode_us),
        (2, 5000, 1200)
    );
    // A legacy sender without extra performance counters is still valid.
    reports.receive(br#"{"t":"s","br":3000,"fps":30,"loss":0}"#, t + second);
    stats.packet(500, 0);
    let next = stats.finish(&reports, t + second * 2, second);
    assert_eq!(
        (next.bitrate_kbps, next.received_kbps, next.loss_permille),
        (3000, 4, 0)
    );
    assert_eq!((next.decode_us, next.encode_us), (0, 0));
    assert_eq!(
        stats.finish(&reports, t + second * 5, second),
        StreamStats::default()
    );
}

#[test]
fn ignore_corrupt_or_unrelated_data_channel_messages() {
    let t = Instant::now();
    let reports = SenderReports::default();
    reports.receive(br#"{"t":"s","br":4294967296,"fps":1,"loss":0}"#, t);
    reports.receive(br#"{"t":"r","br":0,"fps":1,"loss":0}"#, t);
    reports.receive(br#"{"t":"s","br":2000,"fps":1,"loss":1001}"#, t);
    assert!(reports.0.lock().unwrap().is_none());
}
