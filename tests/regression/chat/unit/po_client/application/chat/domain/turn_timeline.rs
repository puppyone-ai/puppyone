use super::*;
use serde_json::json;

fn live_turn(started_at_ms: Option<f64>) -> Turn {
    Turn {
        id: "turn-1".into(),
        status: "running".into(),
        started_at_ms,
        ..Turn::default()
    }
}

/// A running turn's clock is its machine's: at 1, 5, 60 and 240 s after
/// the start it reads exactly that much, whatever its steps say.
#[test]
fn a_live_turn_with_a_start_counts_real_elapsed_time() {
    let start = 1_797_136_271_000.;
    let turn = live_turn(Some(start));
    for seconds in [1., 5., 60., 240.] {
        let model = build_turn_timeline(TurnTimelineInput {
            turn_id: "turn-1",
            turn: Some(&turn),
            summary_duration_ms: None,
            degraded: false,
            live: true,
            now_ms: Some(start + seconds * 1_000.),
            parts: &[],
        });
        assert!(model.clock_known, "{seconds}");
        assert_eq!(model.total_ms, seconds * 1_000., "{seconds}");
    }
}

/// Without a start the turn has no clock: the model says so (the chat
/// reads `Working…`) instead of passing off its 100 ms drawing floor as
/// the time worked.
#[test]
fn a_live_turn_without_a_start_has_no_clock() {
    let turn = live_turn(None);
    for now in [1_797_136_271_000., 1_797_136_511_000.] {
        let model = build_turn_timeline(TurnTimelineInput {
            turn_id: "turn-1",
            turn: Some(&turn),
            summary_duration_ms: None,
            degraded: false,
            live: true,
            now_ms: Some(now),
            parts: &[],
        });
        assert!(!model.clock_known);
    }
    let no_turn = build_turn_timeline(TurnTimelineInput {
        turn_id: "turn-1",
        turn: None,
        summary_duration_ms: None,
        degraded: false,
        live: true,
        now_ms: Some(1_797_136_271_000.),
        parts: &[],
    });
    assert!(!no_turn.clock_known);
}

fn activity_part(
    id: &str,
    kind: &str,
    seq: i64,
    status: &str,
    detail: serde_json::Value,
) -> Arc<Part> {
    Arc::new(Part {
        id: id.into(),
        kind: kind.into(),
        turn_id: Some("turn-1".into()),
        sequence: seq,
        status: status.into(),
        detail: serde_json::from_value(detail).unwrap(),
        ..Part::default()
    })
}

#[test]
fn builds_timeline_with_thinking_tools_output_and_failed_markers() {
    let turn = Turn {
        id: "turn-1".into(),
        status: "completed".into(),
        started_at_ms: Some(10_000.),
        duration_ms: Some(12_400.),
        ..Turn::default()
    };
    let parts = vec![
        activity_part(
            "read-1",
            "tool",
            1,
            "completed",
            json!({"tool": "read", "path": "README.md", "startedAtMs": 11_600, "completedAtMs": 12_400}),
        ),
        activity_part(
            "edit-1",
            "file-change",
            2,
            "completed",
            json!({"tool": "edit", "path": "src/page.js", "startedAtMs": 16_600, "completedAtMs": 16_900}),
        ),
        activity_part(
            "command-1",
            "command",
            3,
            "failed",
            json!({"command": "npm test", "exitCode": 1, "startedAtMs": 16_900, "completedAtMs": 19_000}),
        ),
        Arc::new(Part {
            id: "ans-1".into(),
            kind: "assistant".into(),
            turn_id: Some("turn-1".into()),
            sequence: 4,
            text: "All done.".into(),
            ..Part::default()
        }),
    ];

    let model = build_turn_timeline(TurnTimelineInput {
        turn_id: "turn-1",
        turn: Some(&turn),
        summary_duration_ms: Some(12_400.),
        degraded: false,
        live: false,
        now_ms: None,
        parts: &parts,
    });

    let active_lanes: Vec<TimelineLane> = model.lanes.iter().map(|l| l.lane).collect();
    assert_eq!(
        active_lanes,
        vec![
            TimelineLane::Think,
            TimelineLane::Explore,
            TimelineLane::Run,
            TimelineLane::Edit,
            TimelineLane::Output,
        ]
    );
    assert_eq!(model.total_ms, 12_400.);
    assert_eq!(
        model.ticks_ms,
        vec![0., 2000., 4000., 6000., 8000., 10000., 12000.]
    );
    let think = model
        .lanes
        .iter()
        .find(|l| l.lane == TimelineLane::Think)
        .unwrap();
    let explore = model
        .lanes
        .iter()
        .find(|l| l.lane == TimelineLane::Explore)
        .unwrap();
    let run = model
        .lanes
        .iter()
        .find(|l| l.lane == TimelineLane::Run)
        .unwrap();
    let edit = model
        .lanes
        .iter()
        .find(|l| l.lane == TimelineLane::Edit)
        .unwrap();
    let output = model
        .lanes
        .iter()
        .find(|l| l.lane == TimelineLane::Output)
        .unwrap();
    assert_eq!(explore.step_count, 1);
    assert!((explore.total_ms - 800.).abs() < 1.);
    assert_eq!(edit.step_count, 1);
    assert!((edit.total_ms - 300.).abs() < 1.);
    assert_eq!(run.step_count, 1);
    assert_eq!(run.segments[0].failed.as_deref(), Some("exit 1"));
    // Gaps (0..1600, 2400..6600) are Think; trailing post-tool gap (9000..12400) is Output.
    assert_eq!(think.step_count, 2);
    assert!((think.total_ms - 5_800.).abs() < 1.);
    assert_eq!(output.step_count, 1);
    assert!((output.total_ms - 3_400.).abs() < 1.);
    // Total lane sum equals exact wall-clock turn duration.
    let sum_all: f64 = model.lanes.iter().map(|l| l.total_ms).sum();
    assert!((sum_all - model.total_ms).abs() < 1.);
}

#[test]
fn overlapping_parallel_commands_use_union_duration_and_never_exceed_turn_total() {
    let turn = Turn {
        id: "turn-overlap".into(),
        status: "completed".into(),
        started_at_ms: Some(10_000.),
        duration_ms: Some(24_000.),
        ..Turn::default()
    };
    // Two overlapping Run commands spanning 8.0s..19.5s (11.5s union, 19.2s raw sum).
    let parts = vec![
        activity_part(
            "command-1",
            "command",
            1,
            "completed",
            json!({"command": "rex session rename", "startedAtMs": 18_000, "completedAtMs": 29_500}),
        ),
        activity_part(
            "command-2",
            "command",
            2,
            "completed",
            json!({"command": "python3 -c 'print(1+1)'", "startedAtMs": 21_800, "completedAtMs": 29_500}),
        ),
        Arc::new(Part {
            id: "ans-1".into(),
            kind: "assistant".into(),
            turn_id: Some("turn-overlap".into()),
            sequence: 3,
            text: "2".into(),
            ..Part::default()
        }),
    ];
    let model = build_turn_timeline(TurnTimelineInput {
        turn_id: "turn-overlap",
        turn: Some(&turn),
        summary_duration_ms: Some(24_000.),
        degraded: false,
        live: false,
        now_ms: None,
        parts: &parts,
    });
    let think = model
        .lanes
        .iter()
        .find(|l| l.lane == TimelineLane::Think)
        .unwrap();
    let run = model
        .lanes
        .iter()
        .find(|l| l.lane == TimelineLane::Run)
        .unwrap();
    let output = model
        .lanes
        .iter()
        .find(|l| l.lane == TimelineLane::Output)
        .unwrap();
    assert!((think.total_ms - 8_000.).abs() < 1.);
    assert!((run.total_ms - 11_500.).abs() < 1.);
    assert!((output.total_ms - 4_500.).abs() < 1.);
    assert_eq!(run.step_count, 2);
    let ribbon_total: f64 = model.ribbon.iter().map(|r| r.duration_ms).sum();
    assert!((ribbon_total - 24_000.).abs() < 2.);
}

#[test]
fn tracks_waiting_and_real_streaming_output_without_double_counting_paused_tool() {
    let turn = Turn {
        id: "turn-wait".into(),
        status: "completed".into(),
        started_at_ms: Some(10_000.),
        user_wait_duration_ms: Some(7_000.),
        duration_ms: Some(16_500.),
        ..Turn::default()
    };
    let parts = vec![
        // Command requested at +2.0s, paused awaiting approval +2.0s..+9.0s, executed +9.0s..+12.0s.
        activity_part(
            "command-1",
            "command",
            1,
            "completed",
            json!({"command": "rm -rf build", "startedAtMs": 12_000, "completedAtMs": 22_000}),
        ),
        Arc::new(Part {
            id: "permission:req-1".into(),
            kind: "permission".into(),
            turn_id: Some("turn-wait".into()),
            sequence: 2,
            state: Some("resolved".into()),
            detail: serde_json::from_value(json!({"startedAtMs": 12_000, "completedAtMs": 19_000}))
                .unwrap(),
            ..Part::default()
        }),
        Arc::new(Part {
            id: "ans-1".into(),
            kind: "assistant".into(),
            turn_id: Some("turn-wait".into()),
            sequence: 3,
            text: "Removed build directory.".into(),
            detail: serde_json::from_value(json!({"startedAtMs": 24_000, "completedAtMs": 26_500}))
                .unwrap(),
            ..Part::default()
        }),
    ];
    let model = build_turn_timeline(TurnTimelineInput {
        turn_id: "turn-wait",
        turn: Some(&turn),
        summary_duration_ms: Some(16_500.),
        degraded: false,
        live: false,
        now_ms: None,
        parts: &parts,
    });
    let active: Vec<TimelineLane> = model.lanes.iter().map(|l| l.lane).collect();
    assert_eq!(
        active,
        vec![
            TimelineLane::Think,
            TimelineLane::Run,
            TimelineLane::Waiting,
            TimelineLane::Output,
        ]
    );
    let think = model
        .lanes
        .iter()
        .find(|l| l.lane == TimelineLane::Think)
        .unwrap();
    let run = model
        .lanes
        .iter()
        .find(|l| l.lane == TimelineLane::Run)
        .unwrap();
    let waiting = model
        .lanes
        .iter()
        .find(|l| l.lane == TimelineLane::Waiting)
        .unwrap();
    let output = model
        .lanes
        .iter()
        .find(|l| l.lane == TimelineLane::Output)
        .unwrap();
    assert!((think.total_ms - 4_000.).abs() < 1.); // 0..2s + 12..14s
    assert!((waiting.total_ms - 7_000.).abs() < 1.); // 2..9s
    assert!((run.total_ms - 3_000.).abs() < 1.); // 9..12s (wait carved out!)
    assert!((output.total_ms - 2_500.).abs() < 1.); // 14..16.5s
}

#[test]
fn live_turn_advances_continuously_and_hides_unused_lanes() {
    let turn = Turn {
        id: "turn-live".into(),
        status: "running".into(),
        started_at_ms: Some(10_000.),
        ..Turn::default()
    };
    // Only an Edit step has run so far (no Explore, Run, Waiting, Output).
    let parts = vec![activity_part(
        "edit-live",
        "file-change",
        1,
        "running",
        json!({"tool": "edit", "path": "src/main.rs", "startedAtMs": 12_000}),
    )];
    let model = build_turn_timeline(TurnTimelineInput {
        turn_id: "turn-live",
        turn: Some(&turn),
        summary_duration_ms: None,
        degraded: false,
        live: true,
        now_ms: Some(17_400.),
        parts: &parts,
    });
    assert!(model.live);
    assert!((model.total_ms - 7_400.).abs() < 1.);
    assert!((model.span_ms - model.total_ms).abs() < 1.);
    assert_eq!(model.pending_ms, 0.);
    let active_lanes: Vec<TimelineLane> = model.lanes.iter().map(|l| l.lane).collect();
    assert_eq!(active_lanes, vec![TimelineLane::Think, TimelineLane::Edit]);
    assert!(model.lanes[1].segments[0].running);
}

#[test]
fn live_turn_surfaces_waiting_and_streaming_output_dynamically() {
    let turn = Turn {
        id: "turn-live-wait".into(),
        status: "running".into(),
        started_at_ms: Some(10_000.),
        user_wait_started_at_ms: Some(13_000.),
        ..Turn::default()
    };
    let model = build_turn_timeline(TurnTimelineInput {
        turn_id: "turn-live-wait",
        turn: Some(&turn),
        summary_duration_ms: None,
        degraded: false,
        live: true,
        now_ms: Some(18_000.),
        parts: &[],
    });
    let active: Vec<TimelineLane> = model.lanes.iter().map(|l| l.lane).collect();
    assert_eq!(active, vec![TimelineLane::Think, TimelineLane::Waiting]);
    let waiting = model
        .lanes
        .iter()
        .find(|l| l.lane == TimelineLane::Waiting)
        .unwrap();
    assert!((waiting.total_ms - 5_000.).abs() < 1.);
    assert!(waiting.segments[0].running);
}
