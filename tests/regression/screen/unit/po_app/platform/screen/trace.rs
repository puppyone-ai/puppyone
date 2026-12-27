use super::*;

#[test]
fn draw_counts_frames_once_and_keeps_pixels_separate_from_points() {
    let start = Instant::now();
    let mut trace = Trace::at(start);
    let stats = StreamStats {
        encoded_size: Some((2560, 1662)),
        ..Default::default()
    };
    let draw = |trace: &Trace, ms| {
        trace
            .sample(stats, (2560, 1662))
            .measure(start + Duration::from_millis(ms), 960., 623., 2.)
    };
    assert!(draw(&trace, 0).is_none());
    trace.received();
    let first = draw(&trace, 500).unwrap();
    assert_eq!(first["first_paint_ms"], 500);
    assert!(first["paint_fps"].is_null() && first["input_rtt_us"].is_null());
    assert!(draw(&trace, 600).is_none());
    trace.received();
    assert!(draw(&trace, 900).is_none());
    assert!(draw(&trace, 1200).is_none());
    trace.received();
    let report = draw(&trace, 1500).unwrap();
    assert_eq!(report["paint_fps"], 2);
    assert!(first["max_paint_gap_ms"].is_null());
    assert_eq!(report["max_paint_gap_ms"], 600);
    assert_eq!(report["encoded_px"], serde_json::json!([2560, 1662]));
    assert_eq!(report["paint_px"], serde_json::json!([1920, 1246]));
    let mut next = Trace::at(start + Duration::from_millis(1800));
    next.received();
    let switched = draw(&next, 2100).unwrap();
    assert_eq!(switched["first_paint_ms"], 300);
    assert!(switched["max_paint_gap_ms"].is_null());
    assert_eq!(first["stream"], report["stream"]);
    assert_ne!(switched["stream"], first["stream"]);
    for unavailable in [
        "video_payload_bytes",
        "loss_permille",
        "encode_us",
        "decoded_fps",
        "target_kbps",
        "decode_us",
    ] {
        assert!(first[unavailable].is_null());
    }
}

#[test]
fn zero_loss_and_zero_frames_have_meaning_in_a_measured_window() {
    let now = Instant::now();
    let mut trace = Trace::at(now);
    trace.received();
    let stats = StreamStats {
        first_decode_ms: Some(3),
        bitrate_kbps: 600,
        video_payload_bytes: Some(5_000_000_123),
        encode_us: 1200,
        ..Default::default()
    };
    let sample = trace
        .sample(stats, (512, 384))
        .measure(now, 512., 384., 1.)
        .unwrap();
    assert_eq!(sample["video_payload_bytes"], 5_000_000_123u64);
    assert_eq!(sample["loss_permille"], 0);
    assert_eq!(sample["encoder_fps"], 0);
    assert_eq!(sample["decoded_fps"], 0);
    assert_eq!(sample["encode_us"], 1200);
}
