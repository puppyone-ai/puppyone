//! Extensible per-turn timeline domain model (`timeline-v2.html`): projects a
//! turn's activities, user waits, and assistant output into semantic swimlanes
//! (`Think`, `Explore`, `Run`, `Edit`, `Waiting`, `Output`), a coalesced
//! wall-clock ribbon, nice time-axis ticks, and per-lane union durations —
//! pure Rust, zero GPUI dependency.
use super::activity_presentation::{
    agent_activity_tool_id, command_metadata, command_presentation_for_activity, path_for_activity,
};
use crate::agent::contract::dto::{Part, Turn};
use std::sync::Arc;

/// Semantic work categories rendered as swimlanes in the turn timeline.
/// Extending this enum updates the ribbon, swimlane chart, and breakdown table
/// from one single source of truth.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimelineLane {
    Think,
    Explore,
    Run,
    Edit,
    Waiting,
    Output,
}

impl TimelineLane {
    /// Canonical lane order top-to-bottom.
    pub const ALL: [Self; 6] = [
        Self::Think,
        Self::Explore,
        Self::Run,
        Self::Edit,
        Self::Waiting,
        Self::Output,
    ];

    /// Stable numeric tag for live-lane disclosure animation keys.
    pub const fn tag(self) -> u8 {
        match self {
            Self::Think => 0,
            Self::Explore => 1,
            Self::Run => 2,
            Self::Edit => 3,
            Self::Waiting => 4,
            Self::Output => 5,
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Think => "agent.timeline.lane.think",
            Self::Explore => "agent.timeline.lane.explore",
            Self::Run => "agent.timeline.lane.run",
            Self::Edit => "agent.timeline.lane.edit",
            Self::Waiting => "agent.timeline.lane.waiting",
            Self::Output => "agent.timeline.lane.output",
        }
    }

    /// Priority when two lanes overlap on the same millisecond in the compact
    /// top ribbon (higher wins).
    const fn ribbon_priority(self) -> u8 {
        match self {
            Self::Think => 0,
            Self::Explore => 1,
            Self::Run => 2,
            Self::Edit => 3,
            Self::Output => 4,
            Self::Waiting => 5,
        }
    }
}

/// One coalesced color segment in the compact 120×6px top ribbon.
#[derive(Clone, Debug, PartialEq)]
pub struct RibbonRun {
    pub lane: TimelineLane,
    pub duration_ms: f64,
}

/// One time-bounded step rendered on a swimlane track.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineSegment {
    pub id: String,
    pub lane: TimelineLane,
    /// Short localized verb or label (e.g. `"Read"`, `"Ran"`, `"Thinking"`, `"Waiting"`, `"Output"`).
    pub verb: String,
    /// Concise subject (file basename, command, or search query).
    pub object: String,
    pub start_ms: f64,
    pub end_ms: f64,
    pub running: bool,
    /// Optional failure reason (e.g. `"exit 1"` or `"failed"`).
    pub failed: Option<String>,
}

impl TimelineSegment {
    pub fn duration_ms(&self) -> f64 {
        (self.end_ms - self.start_ms).max(0.)
    }
}

/// Aggregated metrics and segments for one semantic swimlane.
#[derive(Clone, Debug, PartialEq)]
pub struct LaneSummary {
    pub lane: TimelineLane,
    pub segments: Vec<TimelineSegment>,
    pub step_count: usize,
    /// Union duration (ms) of all segments in this lane so overlapping steps
    /// never double-count beyond real wall-clock span.
    pub total_ms: f64,
    pub share_pct: u32,
}

/// Immutable, render-ready timeline projection for one Agent turn.
#[derive(Clone, Debug, PartialEq)]
pub struct TurnTimelineModel {
    pub turn_id: String,
    pub live: bool,
    pub degraded: bool,
    /// Elapsed wall-clock turn duration in milliseconds (`Worked for X` / `Working for X`).
    pub total_ms: f64,
    /// A live turn's clock is known (the machine said when it started), so
    /// `total_ms` is its real elapsed time. Without it a live turn reads
    /// `Working…`, never a made-up `Working for 0.1 s`.
    pub clock_known: bool,
    /// Continuous horizontal axis maximum in milliseconds (`>= total_ms`).
    pub span_ms: f64,
    /// Unfilled trailing time (kept at `0.` for smooth continuous growth).
    pub pending_ms: f64,
    /// Evenly spaced time-axis ticks in milliseconds (`0`, `2000`, `4000`, ...).
    pub ticks_ms: Vec<f64>,
    pub ribbon: Vec<RibbonRun>,
    pub lanes: Vec<LaneSummary>,
}

/// Input arguments for [`build_turn_timeline`].
pub struct TurnTimelineInput<'a> {
    pub turn_id: &'a str,
    pub turn: Option<&'a Turn>,
    pub summary_duration_ms: Option<f64>,
    pub degraded: bool,
    pub live: bool,
    pub now_ms: Option<f64>,
    pub parts: &'a [Arc<Part>],
}

/// Classifies an activity [`Part`] into its semantic [`TimelineLane`].
pub fn classify_part_lane(part: &Part) -> Option<TimelineLane> {
    match part.kind.as_str() {
        "reasoning" | "plan" => Some(TimelineLane::Think),
        "permission" | "question" => Some(TimelineLane::Waiting),
        "command" => {
            let tool = command_presentation_for_activity(part).tool;
            Some(match tool {
                "grep" | "glob" | "read" | "list" => TimelineLane::Explore,
                _ => TimelineLane::Run,
            })
        }
        "file-change" => Some(TimelineLane::Edit),
        "tool" => {
            let tool = agent_activity_tool_id(part);
            if tool == "bash" {
                let cmd_tool = command_presentation_for_activity(part).tool;
                return Some(match cmd_tool {
                    "grep" | "glob" | "read" | "list" => TimelineLane::Explore,
                    _ => TimelineLane::Run,
                });
            }
            Some(match tool.as_str() {
                "edit" | "write" => TimelineLane::Edit,
                "grep" | "glob" | "search" | "read" | "list" | "fetch" => TimelineLane::Explore,
                _ => TimelineLane::Explore,
            })
        }
        _ => None,
    }
}

/// Formats a millisecond value for the compact timeline UI (`12.4 s` or `1m 12s`).
pub fn format_timeline_duration(ms: f64) -> String {
    let clamped = if ms.is_finite() && ms > 0. { ms } else { 0. };
    let secs = clamped / 1000.;
    if secs < 60. {
        format!("{secs:.1} s")
    } else {
        let total_secs = secs.round() as u64;
        let mins = total_secs / 60;
        let rem = total_secs % 60;
        if mins < 60 {
            format!("{mins}m {rem}s")
        } else {
            let hours = mins / 60;
            let rem_mins = mins % 60;
            format!("{hours}h {rem_mins}m")
        }
    }
}

/// Formats an axis tick label cleanly (`0 s`, `2 s`, `1m`, `1m 30s`).
pub fn format_axis_tick(ms: f64) -> String {
    let secs = (ms.max(0.) / 1000.).round() as u64;
    if secs < 60 {
        if ms > 0. && ms < 1000. {
            format!("{:.1} s", ms / 1000.)
        } else {
            format!("{secs} s")
        }
    } else if secs.is_multiple_of(60) {
        format!("{}m", secs / 60)
    } else {
        format!("{}m {}s", secs / 60, secs % 60)
    }
}

/// Projects one turn's parts and timing into a [`TurnTimelineModel`].
pub fn build_turn_timeline(input: TurnTimelineInput<'_>) -> TurnTimelineModel {
    let mut ordered: Vec<&Part> = input.parts.iter().map(|p| &**p).collect();
    ordered.sort_by_key(|p| p.sequence);

    let turn_start_ms = input.turn.and_then(|t| t.started_at_ms);
    let user_wait_started_ms = input
        .turn
        .and_then(|t| t.user_wait_started_at_ms)
        .filter(|v| v.is_finite());
    let user_wait_ms = input
        .turn
        .and_then(|t| t.user_wait_duration_ms)
        .filter(|v| v.is_finite() && *v > 0.)
        .unwrap_or(0.);

    let activity_parts: Vec<(&Part, TimelineLane)> = ordered
        .iter()
        .copied()
        .filter_map(|p| {
            classify_part_lane(p)
                .filter(|lane| *lane != TimelineLane::Waiting)
                .map(|lane| (p, lane))
        })
        .collect();
    let blocker_parts: Vec<&Part> = ordered
        .iter()
        .copied()
        .filter(|p| matches!(p.kind.as_str(), "permission" | "question"))
        .collect();
    let assistant_parts: Vec<&Part> = ordered
        .iter()
        .copied()
        .filter(|p| p.kind == "assistant")
        .collect();
    let has_assistant = assistant_parts
        .iter()
        .any(|p| !p.text.trim().is_empty() || p.streaming);

    // Resolve total wall-clock turn duration (consistent between live and settled).
    let explicit_total = if input.live {
        match (turn_start_ms, input.now_ms) {
            (Some(start), Some(now)) if now >= start => Some((now - start).max(0.)),
            _ => None,
        }
    } else {
        input
            .summary_duration_ms
            .or_else(|| input.turn.and_then(|t| t.duration_ms))
            .filter(|v| v.is_finite() && *v > 0.)
    };

    let raw_spans =
        extract_activity_spans(&activity_parts, turn_start_ms, input.now_ms, input.live);
    let timed_waits = extract_wait_segments(
        &blocker_parts,
        turn_start_ms,
        user_wait_started_ms,
        input.now_ms,
        input.live,
    );
    let timed_outputs =
        extract_output_segments(&assistant_parts, turn_start_ms, input.now_ms, input.live);

    let inferred_from_spans = raw_spans
        .iter()
        .filter_map(|s| s.timed.map(|(_, e)| e))
        .chain(timed_waits.iter().map(|s| s.end_ms))
        .chain(timed_outputs.iter().map(|s| s.end_ms))
        .fold(0f64, f64::max);
    let sum_explicit_durations: f64 = raw_spans
        .iter()
        .filter_map(|s| s.explicit_duration_ms)
        .sum::<f64>()
        + user_wait_ms;

    let clock_known = explicit_total.is_some();
    let total_ms = explicit_total
        .unwrap_or_else(|| inferred_from_spans.max(sum_explicit_durations))
        .max(if input.live { 100. } else { 0. });

    // Clamp real Wait and Output segments to `[0, total_ms]`.
    let mut wait_segments: Vec<TimelineSegment> = timed_waits
        .into_iter()
        .filter_map(|mut seg| {
            seg.start_ms = seg.start_ms.clamp(0., total_ms);
            seg.end_ms = seg.end_ms.clamp(seg.start_ms, total_ms);
            (seg.end_ms > seg.start_ms || seg.running).then_some(seg)
        })
        .collect();
    if wait_segments.is_empty() && user_wait_ms > 0. && total_ms > 0. {
        // Historical fallback when the turn recorded `userWaitDurationMs` without
        // per-request timestamps: place it neatly before the final output window.
        let dur = user_wait_ms.min(total_ms);
        let end = (total_ms * 0.85).max(dur).min(total_ms);
        let start = (end - dur).max(0.);
        wait_segments.push(TimelineSegment {
            id: "wait:summary".into(),
            lane: TimelineLane::Waiting,
            verb: "Waiting for input".into(),
            object: String::new(),
            start_ms: start,
            end_ms: end,
            running: false,
            failed: None,
        });
    }

    let output_segments: Vec<TimelineSegment> = timed_outputs
        .into_iter()
        .filter_map(|mut seg| {
            seg.start_ms = seg.start_ms.clamp(0., total_ms);
            seg.end_ms = seg.end_ms.clamp(seg.start_ms, total_ms);
            (seg.end_ms > seg.start_ms + 10. || seg.running).then_some(seg)
        })
        .collect();

    // Place every non-Think tool activity onto `[0, total_ms]`, then carve out
    // any overlapping Waiting intervals so paused tools waiting on user approval
    // never double-count wait time as execution time.
    let raw_tool_segments =
        place_activity_segments(&raw_spans, total_ms, !output_segments.is_empty());
    let wait_intervals: Vec<(f64, f64)> = wait_segments
        .iter()
        .map(|s| (s.start_ms, s.end_ms))
        .collect();
    let tool_segments = subtract_intervals_from_segments(raw_tool_segments, &wait_intervals);

    // Combine explicit segments (Tools + Waiting + Output) and fill remaining
    // gaps as Thinking (or trailing Output for historical/non-streaming turns).
    let mut explicit_segments =
        Vec::with_capacity(tool_segments.len() + wait_segments.len() + output_segments.len());
    explicit_segments.extend(tool_segments);
    explicit_segments.extend(wait_segments);
    explicit_segments.extend(output_segments.iter().cloned());

    let mut all_segments = fill_thinking_and_output_gaps(
        &explicit_segments,
        !output_segments.is_empty(),
        total_ms,
        has_assistant,
        input.live,
    );
    all_segments.sort_by(|a, b| {
        a.start_ms
            .total_cmp(&b.start_ms)
            .then_with(|| a.end_ms.total_cmp(&b.end_ms))
    });

    let (span_ms, ticks_ms) = compute_axis(total_ms);
    let pending_ms = 0.;

    let ribbon = build_ribbon(&all_segments);
    let denom = total_ms.max(1.);
    // Only surface lanes that actually ran in this turn; unused categories stay
    // hidden and glide in smoothly the moment a step of that kind begins.
    let lanes: Vec<LaneSummary> = TimelineLane::ALL
        .into_iter()
        .filter_map(|lane| {
            let segments: Vec<TimelineSegment> = all_segments
                .iter()
                .filter(|s| s.lane == lane)
                .cloned()
                .collect();
            if segments.is_empty() {
                return None;
            }
            let lane_total = union_duration_ms(&segments);
            let step_count = count_unique_steps(&segments);
            let share_pct = if total_ms > 0. {
                ((lane_total / denom) * 100.).round().clamp(0., 100.) as u32
            } else {
                0
            };
            Some(LaneSummary {
                lane,
                segments,
                step_count,
                total_ms: lane_total,
                share_pct,
            })
        })
        .collect();

    TurnTimelineModel {
        turn_id: input.turn_id.to_owned(),
        live: input.live,
        degraded: input.degraded,
        total_ms,
        clock_known,
        span_ms,
        pending_ms,
        ticks_ms,
        ribbon,
        lanes,
    }
}

/// Computes merged union duration across possibly overlapping intervals in a lane
/// so concurrent steps never double-count past real wall-clock time.
fn union_duration_ms(segments: &[TimelineSegment]) -> f64 {
    let mut intervals: Vec<(f64, f64)> = segments
        .iter()
        .filter_map(|s| (s.end_ms > s.start_ms).then_some((s.start_ms, s.end_ms)))
        .collect();
    if intervals.is_empty() {
        return 0.;
    }
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f64, f64)> = Vec::with_capacity(intervals.len());
    for (s, e) in intervals {
        if let Some(last) = merged.last_mut()
            && s <= last.1
        {
            last.1 = last.1.max(e);
        } else {
            merged.push((s, e));
        }
    }
    merged.into_iter().map(|(s, e)| e - s).sum()
}

/// Counts distinct logical steps in a lane (a tool split around a wait window
/// shares one base ID prefix before `#part-` and still counts as 1 step).
fn count_unique_steps(segments: &[TimelineSegment]) -> usize {
    let mut seen = std::collections::HashSet::with_capacity(segments.len());
    for seg in segments {
        let base = seg.id.split("#part-").next().unwrap_or(&seg.id);
        seen.insert(base);
    }
    seen.len()
}

/// Subtracts wait intervals from overlapping tool segments so time paused on
/// user approval/questions belongs exclusively to the `Waiting` lane.
fn subtract_intervals_from_segments(
    segments: Vec<TimelineSegment>,
    waits: &[(f64, f64)],
) -> Vec<TimelineSegment> {
    if waits.is_empty() {
        return segments;
    }
    let mut merged_waits = waits.to_vec();
    merged_waits.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut clean_waits: Vec<(f64, f64)> = Vec::new();
    for (s, e) in merged_waits {
        if e <= s {
            continue;
        }
        if let Some(last) = clean_waits.last_mut()
            && s <= last.1
        {
            last.1 = last.1.max(e);
        } else {
            clean_waits.push((s, e));
        }
    }
    if clean_waits.is_empty() {
        return segments;
    }
    let mut out = Vec::with_capacity(segments.len());
    for seg in segments {
        let mut pieces = vec![(seg.start_ms, seg.end_ms)];
        for &(ws, we) in &clean_waits {
            let mut next = Vec::with_capacity(pieces.len());
            for (ps, pe) in pieces {
                if we <= ps || ws >= pe {
                    next.push((ps, pe));
                } else {
                    if ws > ps + 10. {
                        next.push((ps, ws));
                    }
                    if pe > we + 10. {
                        next.push((we, pe));
                    }
                }
            }
            pieces = next;
        }
        let count = pieces.len();
        for (idx, (ps, pe)) in pieces.into_iter().enumerate() {
            let mut cloned = seg.clone();
            if count > 1 {
                cloned.id = format!("{}#part-{idx}", seg.id);
            }
            cloned.start_ms = ps;
            cloned.end_ms = pe;
            cloned.running = seg.running && idx + 1 == count;
            out.push(cloned);
        }
    }
    out
}

fn extract_wait_segments(
    blockers: &[&Part],
    turn_start_ms: Option<f64>,
    user_wait_started_ms: Option<f64>,
    now_ms: Option<f64>,
    live: bool,
) -> Vec<TimelineSegment> {
    let mut out = Vec::new();
    let mut has_live_pending = false;
    if let Some(t0) = turn_start_ms {
        for part in blockers {
            let detail = part.detail.view();
            let Some(s_abs) = detail.finite("startedAtMs") else {
                continue;
            };
            let pending = part.state.as_deref() == Some("pending");
            let s = (s_abs - t0).max(0.);
            let e = if let Some(c_abs) = detail.finite("completedAtMs") {
                (c_abs - t0).max(s)
            } else if pending && live {
                has_live_pending = true;
                now_ms.map_or(s, |now| (now - t0).max(s))
            } else {
                s
            };
            if e > s || (pending && live) {
                let verb = if part.kind == "question" {
                    "Waiting for answer"
                } else {
                    "Waiting for approval"
                };
                out.push(TimelineSegment {
                    id: part.id.clone(),
                    lane: TimelineLane::Waiting,
                    verb: verb.to_owned(),
                    object: String::new(),
                    start_ms: s,
                    end_ms: e,
                    running: pending && live,
                    failed: None,
                });
            }
        }
        // Live turn currently waiting for user input via `Turn.userWaitStartedAtMs`
        // even if blocker part didn't carry timestamps yet.
        if live
            && !has_live_pending
            && let (Some(ws), Some(now)) = (user_wait_started_ms, now_ms)
        {
            let s = (ws - t0).max(0.);
            let e = (now - t0).max(s);
            out.push(TimelineSegment {
                id: "wait:live".into(),
                lane: TimelineLane::Waiting,
                verb: "Waiting for input".into(),
                object: String::new(),
                start_ms: s,
                end_ms: e,
                running: true,
                failed: None,
            });
        }
    }
    out
}

fn extract_output_segments(
    assistants: &[&Part],
    turn_start_ms: Option<f64>,
    now_ms: Option<f64>,
    live: bool,
) -> Vec<TimelineSegment> {
    let Some(t0) = turn_start_ms else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for part in assistants {
        let detail = part.detail.view();
        let Some(s_abs) = detail.finite("startedAtMs") else {
            continue;
        };
        let s = (s_abs - t0).max(0.);
        let e = if let Some(c_abs) = detail.finite("completedAtMs") {
            (c_abs - t0).max(s)
        } else if part.streaming && live {
            now_ms.map_or(s, |now| (now - t0).max(s))
        } else {
            s
        };
        if e > s + 10. || (part.streaming && live) {
            out.push(TimelineSegment {
                id: part.id.clone(),
                lane: TimelineLane::Output,
                verb: if part.streaming && live {
                    "Writing the answer"
                } else {
                    "Wrote the answer"
                }
                .to_owned(),
                object: String::new(),
                start_ms: s,
                end_ms: e,
                running: part.streaming && live,
                failed: None,
            });
        }
    }
    out
}

struct RawSpan<'a> {
    part: &'a Part,
    lane: TimelineLane,
    timed: Option<(f64, f64)>,
    explicit_duration_ms: Option<f64>,
    running: bool,
    failed: Option<String>,
}

fn extract_activity_spans<'a>(
    activities: &[(&'a Part, TimelineLane)],
    turn_start_ms: Option<f64>,
    now_ms: Option<f64>,
    live: bool,
) -> Vec<RawSpan<'a>> {
    activities
        .iter()
        .map(|(part, lane)| {
            let running = matches!(
                part.status.as_str(),
                "running" | "pending" | "in-progress" | "queued"
            );
            let failed = extract_failure_label(part);
            let (_, cmd_duration) = command_metadata(*part);
            let detail = part.detail.view();
            let explicit_duration_ms = cmd_duration
                .or_else(|| detail.finite("durationMs"))
                .or_else(|| detail.finite("elapsedMs"))
                .filter(|v| v.is_finite() && *v > 0.);
            let started_abs = detail.finite("startedAtMs");
            let completed_abs = detail.finite("completedAtMs");
            let timed = match (turn_start_ms, started_abs) {
                (Some(t0), Some(s_abs)) => {
                    let s = (s_abs - t0).max(0.);
                    let e = if let Some(c_abs) = completed_abs {
                        (c_abs - t0).max(s)
                    } else if let Some(dur) = explicit_duration_ms {
                        s + dur
                    } else if running && live {
                        now_ms.map_or(s, |now| (now - t0).max(s))
                    } else {
                        s
                    };
                    Some((s, e))
                }
                _ => None,
            };
            RawSpan {
                part,
                lane: *lane,
                timed,
                explicit_duration_ms,
                running,
                failed,
            }
        })
        .collect()
}

fn place_activity_segments(
    raw: &[RawSpan<'_>],
    total_ms: f64,
    has_timed_output: bool,
) -> Vec<TimelineSegment> {
    let tool_spans: Vec<&RawSpan<'_>> = raw
        .iter()
        .filter(|s| s.lane != TimelineLane::Think)
        .collect();
    if tool_spans.is_empty() || total_ms <= 0. {
        return Vec::new();
    }

    // If at least half of tool spans carry real monotonic timestamps inside
    // `[0, total_ms]`, honor real timestamps directly.
    let timed_count = tool_spans
        .iter()
        .filter(|s| s.timed.is_some_and(|(a, b)| b > a || s.running))
        .count();

    if timed_count > 0 && timed_count * 2 >= tool_spans.len() {
        let mut cursor = 0f64;
        return tool_spans
            .iter()
            .map(|span| {
                let (s, e) = match span.timed {
                    Some((a, b)) => {
                        let start = a.clamp(0., total_ms);
                        let min_end = (start + (total_ms * 0.015).min(150.)).min(total_ms);
                        let end = b.clamp(min_end, total_ms);
                        cursor = cursor.max(end);
                        (start, end)
                    }
                    None => {
                        let dur = span
                            .explicit_duration_ms
                            .unwrap_or_else(|| (total_ms * 0.05).clamp(120., 600.));
                        let start = cursor.min((total_ms - dur).max(0.));
                        let end = (start + dur).min(total_ms);
                        cursor = end;
                        (start, end)
                    }
                };
                make_segment(span, s, e)
            })
            .collect();
    }

    // Fallback for historical / Cloud / untimed replays: distribute tool spans
    // cleanly inside `[lead_think, total_ms - tail_output]` preserving order
    // and honoring any explicit `durationMs` values.
    let lead = total_ms * 0.12;
    let tail = if has_timed_output {
        total_ms * 0.06
    } else {
        total_ms * 0.14
    };
    let budget = (total_ms - lead - tail).max(total_ms * 0.5);
    let weights: Vec<f64> = tool_spans
        .iter()
        .map(|s| {
            s.explicit_duration_ms.unwrap_or(match s.lane {
                TimelineLane::Run => 1200.,
                TimelineLane::Edit => 500.,
                TimelineLane::Explore => 350.,
                TimelineLane::Think | TimelineLane::Waiting | TimelineLane::Output => 400.,
            })
        })
        .collect();
    let weight_sum: f64 = weights.iter().sum::<f64>().max(1.);
    // Reserve modest thinking gaps between lane transitions (`~15%` of budget).
    let transitions = tool_spans
        .windows(2)
        .filter(|w| w[0].lane != w[1].lane)
        .count();
    let gap_budget = if transitions > 0 {
        (budget * 0.18).min(transitions as f64 * 800.)
    } else {
        0.
    };
    let work_budget = (budget - gap_budget).max(budget * 0.65);
    let per_transition = if transitions > 0 {
        gap_budget / transitions as f64
    } else {
        0.
    };

    let mut out = Vec::with_capacity(tool_spans.len());
    let mut cursor = lead;
    for (idx, (span, weight)) in tool_spans.iter().zip(weights.iter()).enumerate() {
        if idx > 0 && tool_spans[idx - 1].lane != span.lane {
            cursor += per_transition;
        }
        let dur = (work_budget * (*weight / weight_sum)).max(1.);
        let start = cursor.min(total_ms);
        let end = (start + dur).min(total_ms);
        cursor = end;
        out.push(make_segment(span, start, end));
    }
    out
}

fn fill_thinking_and_output_gaps(
    explicit_segments: &[TimelineSegment],
    has_timed_output: bool,
    total_ms: f64,
    has_assistant: bool,
    live: bool,
) -> Vec<TimelineSegment> {
    let mut out = explicit_segments.to_vec();
    if total_ms <= 0. {
        return out;
    }
    // Merge occupied intervals (Tools + Waiting + timed Output) to identify
    // true Thinking gaps (and fallback trailing Output when assistant timestamps
    // are absent on historical or non-streaming turns).
    let mut busy: Vec<(f64, f64)> = explicit_segments
        .iter()
        .map(|s| (s.start_ms, s.end_ms))
        .collect();
    busy.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (s, e) in busy {
        if let Some(last) = merged.last_mut()
            && s <= last.1 + 40.
        {
            last.1 = last.1.max(e);
        } else {
            merged.push((s, e));
        }
    }

    let min_gap = (total_ms * 0.015).clamp(40., 180.);
    let mut gaps: Vec<(f64, f64)> = Vec::new();
    let mut cursor = 0f64;
    for (s, e) in &merged {
        if *s - cursor >= min_gap {
            gaps.push((cursor, *s));
        }
        cursor = cursor.max(*e);
    }
    if total_ms - cursor >= min_gap || (merged.is_empty() && total_ms > 0.) {
        gaps.push((cursor, total_ms));
    }

    let gap_count = gaps.len();
    for (idx, (s, e)) in gaps.into_iter().enumerate() {
        let is_trailing_output =
            !has_timed_output && idx + 1 == gap_count && !live && has_assistant;
        if is_trailing_output {
            out.push(TimelineSegment {
                id: format!("output:tail:{idx}"),
                lane: TimelineLane::Output,
                verb: "Wrote the answer".to_owned(),
                object: String::new(),
                start_ms: s,
                end_ms: e,
                running: false,
                failed: None,
            });
        } else {
            out.push(TimelineSegment {
                id: format!("think:{idx}"),
                lane: TimelineLane::Think,
                verb: "Thinking".to_owned(),
                object: String::new(),
                start_ms: s,
                end_ms: e,
                running: live && idx + 1 == gap_count && (total_ms - e).abs() < 1.,
                failed: None,
            });
        }
    }
    out
}

fn make_segment(span: &RawSpan<'_>, start_ms: f64, end_ms: f64) -> TimelineSegment {
    let (verb, object) = describe_step(span.part, span.lane, span.running);
    TimelineSegment {
        id: span.part.id.clone(),
        lane: span.lane,
        verb,
        object,
        start_ms,
        end_ms,
        running: span.running,
        failed: span.failed.clone(),
    }
}

fn describe_step(part: &Part, lane: TimelineLane, running: bool) -> (String, String) {
    let raw_path = path_for_activity(part);
    let path = (!raw_path.is_empty()).then(|| {
        let trimmed = raw_path.trim_end_matches('/');
        trimmed.rsplit('/').next().unwrap_or(trimmed).to_owned()
    });
    let query = part
        .detail
        .text("query")
        .or_else(|| {
            part.detail
                .record("input")
                .and_then(|i| i.text("query").or_else(|| i.text("pattern")))
        })
        .filter(|q| !q.trim().is_empty())
        .map(str::to_owned);
    match lane {
        TimelineLane::Run => {
            let cmd = command_presentation_for_activity(part).summary;
            let verb = if running { "Running" } else { "Ran" };
            (verb.to_owned(), cmd)
        }
        TimelineLane::Edit => {
            let tool = agent_activity_tool_id(part);
            let verb = if tool == "write" {
                if running { "Writing" } else { "Wrote" }
            } else if running {
                "Editing"
            } else {
                "Edited"
            };
            (verb.to_owned(), path.unwrap_or_else(|| part.label.clone()))
        }
        TimelineLane::Explore => {
            let tool = agent_activity_tool_id(part);
            let effective = if part.kind == "command" || tool == "bash" {
                command_presentation_for_activity(part).tool.to_owned()
            } else {
                tool
            };
            match effective.as_str() {
                "grep" | "glob" | "search" => (
                    if running { "Searching" } else { "Searched" }.to_owned(),
                    query.or(path).unwrap_or_else(|| part.label.clone()),
                ),
                "list" => (
                    if running { "Listing" } else { "Listed" }.to_owned(),
                    path.unwrap_or_else(|| part.label.clone()),
                ),
                "read" => (
                    if running { "Reading" } else { "Read" }.to_owned(),
                    path.unwrap_or_else(|| part.label.clone()),
                ),
                _ => (
                    if !part.label.is_empty() {
                        part.label.clone()
                    } else if running {
                        "Exploring".to_owned()
                    } else {
                        "Explored".to_owned()
                    },
                    path.unwrap_or_default(),
                ),
            }
        }
        TimelineLane::Think => ("Thinking".to_owned(), String::new()),
        TimelineLane::Waiting => ("Waiting for input".to_owned(), String::new()),
        TimelineLane::Output => (
            if running {
                "Writing the answer"
            } else {
                "Wrote the answer"
            }
            .to_owned(),
            String::new(),
        ),
    }
}

fn extract_failure_label(part: &Part) -> Option<String> {
    if !matches!(part.status.as_str(), "failed" | "warning" | "blocked") {
        return None;
    }
    let (exit_code, _) = command_metadata(part);
    if let Some(code) = exit_code {
        let code = code.round() as i64;
        if code != 0 {
            return Some(format!("exit {code}"));
        }
    }
    Some("failed".to_owned())
}

/// Sweep-line ribbon partitioning so overlapping steps never inflate a lane's
/// share of the compact top summary ribbon.
fn build_ribbon(segments: &[TimelineSegment]) -> Vec<RibbonRun> {
    let mut points: Vec<f64> = Vec::with_capacity(segments.len() * 2);
    for seg in segments {
        if seg.end_ms > seg.start_ms {
            points.push(seg.start_ms);
            points.push(seg.end_ms);
        }
    }
    if points.len() < 2 {
        return Vec::new();
    }
    points.sort_by(|a, b| a.total_cmp(b));
    points.dedup_by(|a, b| (*a - *b).abs() < 1e-3);

    let mut runs: Vec<RibbonRun> = Vec::new();
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let dur = b - a;
        if dur <= 1e-3 {
            continue;
        }
        let mid = (a + b) * 0.5;
        let dominant = segments
            .iter()
            .filter(|s| s.start_ms <= mid && mid <= s.end_ms && s.end_ms > s.start_ms)
            .max_by_key(|s| s.lane.ribbon_priority())
            .map(|s| s.lane);
        let Some(lane) = dominant else {
            continue;
        };
        if let Some(last) = runs.last_mut()
            && last.lane == lane
        {
            last.duration_ms += dur;
        } else {
            runs.push(RibbonRun {
                lane,
                duration_ms: dur,
            });
        }
    }
    runs
}

/// Chooses continuous axis span (`span_ms = total_ms.max(1000.)`) and clean
/// human tick spacing so live bars glide forward smoothly with zero threshold jumps.
fn compute_axis(total_ms: f64) -> (f64, Vec<f64>) {
    let span_ms = total_ms.max(1000.);
    const STEPS_MS: &[f64] = &[
        500., 1_000., 2_000., 5_000., 10_000., 15_000., 30_000., 60_000., 120_000., 300_000.,
        600_000.,
    ];
    let step = STEPS_MS
        .iter()
        .copied()
        .find(|s| span_ms / *s <= 6.5)
        .unwrap_or((span_ms / 5.).ceil());
    let mut ticks = Vec::new();
    let mut t = 0f64;
    while t <= span_ms + 1. {
        ticks.push(t);
        t += step;
        if ticks.len() >= 10 {
            break;
        }
    }
    (span_ms, ticks)
}

#[cfg(test)]
mod unit_tests {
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
                detail: serde_json::from_value(
                    json!({"startedAtMs": 12_000, "completedAtMs": 19_000}),
                )
                .unwrap(),
                ..Part::default()
            }),
            Arc::new(Part {
                id: "ans-1".into(),
                kind: "assistant".into(),
                turn_id: Some("turn-wait".into()),
                sequence: 3,
                text: "Removed build directory.".into(),
                detail: serde_json::from_value(
                    json!({"startedAtMs": 24_000, "completedAtMs": 26_500}),
                )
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
}
