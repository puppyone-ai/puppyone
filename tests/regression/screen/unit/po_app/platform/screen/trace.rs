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
    assert_eq!(report["encoded_px"], serde_json::json!([2560, 1662]));
    assert_eq!(report["paint_px"], serde_json::json!([1920, 1246]));
    let mut next = Trace::at(start + Duration::from_millis(1800));
    next.received();
    assert_eq!(draw(&next, 2100).unwrap()["first_paint_ms"], 300);
}
