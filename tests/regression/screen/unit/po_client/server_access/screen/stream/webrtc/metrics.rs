use super::*;

#[test]
fn receive_rate_is_measured_and_loss_recovers_without_a_ui_writeback() {
    let mut stats = ReceiveWindow::default();
    let t = Instant::now();
    let second = Duration::from_secs(1);
    let reports = SenderReports::new(t);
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
    assert_eq!(result.video_payload_bytes, Some(99_000));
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
    assert_eq!(next.video_payload_bytes, Some(99_500));
    // Expiring sender metrics must not reset the local track's running total.
    assert_eq!(
        stats.finish(&reports, t + second * 5, second),
        StreamStats {
            video_payload_bytes: Some(99_500),
            ..StreamStats::default()
        }
    );
}

#[test]
fn ignore_corrupt_or_unrelated_data_channel_messages() {
    let t = Instant::now();
    let reports = SenderReports::new(t);
    reports.receive(br#"{"t":"s","br":4294967296,"fps":1,"loss":0}"#, t);
    reports.receive(br#"{"t":"r","br":0,"fps":1,"loss":0}"#, t);
    reports.receive(br#"{"t":"s","br":2000,"fps":1,"loss":1001}"#, t);
    assert!(reports.state.lock().unwrap().sender.is_none());
}

#[test]
fn only_fresh_matched_probes_measure_the_input_channel() {
    let t = Instant::now();
    let at = |ms| t + Duration::from_millis(ms);
    let reports = SenderReports::new(t);
    let mut window = ReceiveWindow::default();
    let legacy = br#"{"t":"s","br":4000,"fps":30,"loss":0}"#;
    let modern=br#"{"t":"s","br":4000,"fps":25,"loss":0,"w":2560,"h":1662,"fps_limit":30,"skipped":2,"probe":true}"#;
    assert!(reports.receive(legacy, t).is_none());
    reports.first_decode(at(700));
    reports.first_decode(at(900));
    let ping = reports.receive(modern, at(1000)).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&ping).unwrap(),
        serde_json::json!({"t":"ping","n":1})
    );
    assert!(reports.receive(modern, at(1001)).is_none());
    reports.receive(br#"{"t":"pong","n":2}"#, at(1010));
    let second = Duration::from_secs(1);
    assert!(
        window
            .finish(&reports, at(1011), second)
            .input_rtt_us
            .is_none()
    );
    reports.receive(br#"{"t":"pong","n":1}"#, at(1030));
    reports.receive(br#"{"t":"pong","n":1}"#, at(1800));
    let result = window.finish(&reports, at(2000), second);
    assert_eq!(result.first_decode_ms, Some(700));
    assert_eq!(result.input_rtt_us, Some(30000));
    assert_eq!(result.encoded_size, Some((2560, 1662)));
    assert_eq!(result.fps_limit, Some(30));
    assert_eq!(result.skipped_frames, Some(2));
    assert!(reports.receive(modern, at(3000)).is_some());
    reports.receive(br#"{"t":"pong","n":2}"#, at(7000));
    let stale = window.finish(&reports, at(7000), second);
    assert_eq!(stale.input_rtt_us, None);
    assert_eq!(stale.encoded_size, None);
    assert_eq!(stale.first_decode_ms, Some(700));
}

#[test]
fn only_a_coherent_explicit_pause_provides_bounded_preview_grace() {
    let t = Instant::now();
    let reports = SenderReports::new(t);
    let second = Duration::from_secs(1);
    let mut window = ReceiveWindow::default();
    reports.receive(
        br#"{"t":"s","br":400,"fps":1,"loss":0,"budget_kbps":0,"fps_limit":0}"#,
        t,
    );
    assert_eq!(reports.preview_grace(t), None);
    reports.receive(
        br#"{"t":"s","br":0,"fps":0,"loss":0,"budget_kbps":0,"coalesced":2,"fps_limit":0}"#,
        t,
    );
    assert_eq!(reports.preview_grace(t + second), Some(second * 14));
    let stats = window.finish(&reports, t + second, second);
    assert_eq!(stats.coalesced_frames, Some(2));
    assert_eq!(stats.budget_kbps, Some(0));
    assert_eq!(stats.first_decode_ms, None);
    assert_eq!(
        window.finish(&reports, t + second * 4, second).budget_kbps,
        None
    );
    reports.receive(
        br#"{"t":"s","br":400,"fps":2,"loss":0,"budget_kbps":240}"#,
        t + second * 10,
    );
    assert_eq!(
        window.finish(&reports, t + second * 11, second).budget_kbps,
        Some(240)
    );
    assert_eq!(reports.preview_grace(t + second * 15), None);
}

#[test]
fn payload_total_keeps_sub_kilobit_windows_across_four_gib_and_resets_per_track() {
    let t = Instant::now();
    let second = Duration::from_secs(1);
    let reports = SenderReports::new(t);
    let mut stats = ReceiveWindow::default();
    stats.packet(u32::MAX as usize, 0);
    let large = stats.finish(&reports, t + second, second);
    assert_eq!(large.video_payload_bytes, Some(u64::from(u32::MAX)));
    stats.packet(13, 1);
    let idle = stats.finish(&reports, t + second * 2, second);
    assert_eq!(idle.received_kbps, 0);
    assert_eq!(idle.video_payload_bytes, Some(u64::from(u32::MAX) + 13));
    let fresh = ReceiveWindow::default().finish(&reports, t + second * 3, second);
    assert_eq!(fresh.video_payload_bytes, Some(0));
    assert_eq!(StreamStats::default().video_payload_bytes, None);
}
