//! Top-of-turn summary bar + expandable swimlane timeline chart and
//! breakdown table (`timeline-v2.html`), with Left-Sidebar-grade silky
//! disclosure motion, unified corner radii, and exact column alignment.
use super::super::theme::{AgentTheme, TurnTimelinePalette};
use super::{DisclosureFrame, MeasuredHeight, disclosure_reveal};
use crate::features::chat_session::domain::turn_timeline::{
    LaneSummary, TimelineLane, TimelineSegment, TurnTimelineModel, format_axis_tick,
    format_timeline_duration,
};
use crate::localization::t;
use crate::theme;
use crate::theme::visuals;
use crate::ui::components::{Icon, tooltip};
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;
use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;
use std::rc::Rc;

type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Prefix for per-lane live reveal keys inside [`crate::ui::disclosure::DisclosureTracker`].
pub const TIMELINE_LIVE_LANE_KEY_PREFIX: &str = "live-lane";

/// Canonical disclosure key for a live timeline lane row.
pub fn live_lane_key(row_id: &str, lane_tag: u8) -> String {
    format!("{TIMELINE_LIVE_LANE_KEY_PREFIX}:{row_id}:{lane_tag}")
}

/// Render props for [`turn_timeline_row`].
pub struct TurnTimelineProps<'a> {
    pub row_id: &'a str,
    pub layout: Option<&'a po_ui_templates::ui::View>,
    pub header_label: String,
    pub selector: String,
    pub model: &'a TurnTimelineModel,
    pub expanded: bool,
    pub disclosure: DisclosureFrame,
    pub card_height: MeasuredHeight,
    pub lane_disclosures: &'a HashMap<TimelineLane, (DisclosureFrame, MeasuredHeight)>,
    pub table_mode: bool,
    pub on_toggle_expand: Handler,
    pub on_toggle_table: Handler,
}

/// The pending indicator and collapsed turn header occupy the same line.
pub(crate) fn turn_status_height() -> f32 {
    28_f32
        .max(theme::ty().right.meta_line_height)
        .max(visuals::lines().body)
}

/// Renders one turn's top summary line (`Thinking •••` / `Working · 6s •••`
/// while live, settling to `Worked for 12s` on the exact same left edge) and,
/// when expanded or smoothly retracting, its summary ribbon and dynamic
/// swimlane chart or tabular breakdown.
pub fn turn_timeline_row(props: TurnTimelineProps<'_>, a: &AgentTheme) -> AnyElement {
    let row_id = props.row_id;
    let on_toggle = props.on_toggle_expand.clone();
    let selector = props.selector;
    let hover_bg = a.row_hover;
    let text_hover = a.text_muted;

    let live_dots: Option<AnyElement> = props.model.live.then(|| {
        crate::ui::loading::LoadingMark::new(SharedString::from(format!("turn-live-dots:{row_id}")))
            .size(crate::ui::loading::LoaderSize::Xs)
            .bounce()
            .color(a.text_meta)
            .silent()
            .into_any_element()
    });

    let group = SharedString::from(format!("turn-timeline-head-g:{row_id}"));
    let title = |text: String| div().min_w_0().truncate().child(text).into_any_element();
    let summary = if let Some(view) = props.layout {
        use po_ui_templates::ui::{ActivityPart, Kind};
        crate::features::ui_templates::draw_scene(view, None, |slot| match slot {
            Kind::ActivityPart(ActivityPart::Title) => Some(title(props.header_label.clone())),
            // The header stays compact until the user opens the timeline,
            // including when the inherited Default supplies a ribbon slot.
            Kind::ActivityPart(ActivityPart::Ribbon) if props.expanded => {
                Some(render_ribbon(
                    props.model,
                    &a.timeline,
                    view.find(slot).map(|v| &v.style),
                ))
            }
            _ => None,
        })
    } else {
        title(props.header_label)
    };
    let chevron_visible = props.expanded || props.disclosure.animating;
    let chevron_angle = props.disclosure.openness * FRAC_PI_2;
    let chevron = div()
        .w(px(visuals::tools().icon))
        .h(px(visuals::tools().icon))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .opacity(if chevron_visible { 1. } else { 0. })
        .group_hover(group.clone(), |s| s.opacity(1.))
        .child(
            Icon::new("chevron-right")
                .with_size(px(visuals::tools().icon))
                .stroke(1.7)
                .color(a.text_meta)
                .when(chevron_angle > 0.001, |icon| icon.rotate(chevron_angle)),
        );

    // Outer `mx(4px)` + inner `px(6px)` matches `step_line` below pixel-for-pixel:
    // hover wash spans `[4, W-4]`, text starts at `10px`, chevron aligns at `W-10px`.
    let header = h_flex()
        .id(SharedString::from(format!("turn-timeline-head:{row_id}")))
        .group(group)
        .debug_selector(move || selector)
        .mx(px(visuals::tools().outer_margin))
        .min_h(px(turn_status_height()))
        .px(px(visuals::tools().row_padding))
        .gap(px(visuals::spacing().control))
        .items_center()
        .rounded(px(visuals::tools().row_radius))
        .text_size(px(theme::ty().right.code))
        .line_height(px(visuals::lines().body))
        .text_color(a.text_meta)
        .cursor(theme::navigation_cursor())
        .hover(move |s| s.bg(hover_bg).text_color(text_hover))
        .on_click(move |_, window, cx| on_toggle(window, cx))
        .child(summary)
        .children(live_dots)
        .child(div().flex_1().min_w_0())
        .child(chevron);

    let mut column = v_flex().w_full().min_w_0().child(header);
    if props.disclosure.visible(props.expanded) {
        use po_ui_templates::ui::{ActivityPart, Kind};
        // Keep the native ribbon inside the card unless the template already
        // mounted it in the summary.
        let header_has_ribbon = props
            .layout
            .is_some_and(|v| v.has(&Kind::ActivityPart(ActivityPart::Ribbon)));
        let card = render_expanded_card(
            row_id,
            props.model,
            props.table_mode,
            !header_has_ribbon,
            props.lane_disclosures,
            props.on_toggle_table,
            a,
        );
        column = column.child(disclosure_reveal(card, props.disclosure, props.card_height));
    }
    column.into_any_element()
}

fn lane_color(lane: TimelineLane, tl: &TurnTimelinePalette) -> Rgba {
    match lane {
        TimelineLane::Think => tl.think,
        TimelineLane::Explore => tl.explore,
        TimelineLane::Run => tl.run,
        TimelineLane::Edit => tl.edit,
        TimelineLane::Waiting => tl.waiting,
        TimelineLane::Output => tl.output,
    }
}

fn render_ribbon(
    model: &TurnTimelineModel,
    tl: &TurnTimelinePalette,
    style: Option<&po_ui_templates::ui::Style>,
) -> AnyElement {
    let width = style
        .and_then(|s| s.w)
        .unwrap_or(visuals::tools().ribbon_width);
    let height = style
        .and_then(|s| s.h)
        .unwrap_or(visuals::tools().ribbon_height);
    let gap = style.map_or(visuals::tools().ribbon_gap, |s| s.gap);
    let radius = style.map_or(1.5, |s| s.corners[0]);
    let ink = style.and_then(|s| s.ink).map(theme::template_color);
    let segment = |lane| {
        if let Some(colors) = style.and_then(|s| s.lanes) {
            return theme::template_color(match lane {
                TimelineLane::Think => colors.think,
                TimelineLane::Explore => colors.explore,
                TimelineLane::Run => colors.run,
                TimelineLane::Edit => colors.edit,
                TimelineLane::Waiting => colors.waiting,
                TimelineLane::Output => colors.output,
            });
        }
        ink.unwrap_or_else(|| lane_color(lane, tl))
    };
    let run_count = model.ribbon.len() + usize::from(model.pending_ms > 0.);
    if run_count == 0 {
        return div()
            .debug_selector(|| "agent-turn-timeline-ribbon".into())
            .w(px(width))
            .h(px(height))
            .flex_none()
            .rounded(px(visuals::corners().marker))
            .bg(tl.lane_track)
            .into_any_element();
    }
    let total_gap = gap * run_count.saturating_sub(1) as f32;
    let usable = (width - total_gap).max(20.);
    let denom =
        (model.ribbon.iter().map(|r| r.duration_ms).sum::<f64>() + model.pending_ms).max(1.);

    let mut bar = h_flex()
        .debug_selector(|| "agent-turn-timeline-ribbon".into())
        .w(px(width))
        .h(px(height))
        .flex_none()
        .gap(px(gap))
        .items_center()
        .overflow_hidden();

    for run in &model.ribbon {
        let w = ((run.duration_ms / denom) as f32 * usable).max(2.);
        bar = bar.child(
            div()
                .w(px(w))
                .h_full()
                .flex_shrink_1()
                .rounded(px(radius))
                .bg(segment(run.lane)),
        );
    }
    if model.pending_ms > 0. {
        let w = ((model.pending_ms / denom) as f32 * usable).max(4.);
        bar = bar.child(
            div()
                .w(px(w))
                .h_full()
                .flex_1()
                .rounded(px(radius))
                .bg(tl.grid),
        );
    }
    bar.into_any_element()
}

fn render_expanded_card(
    row_id: &str,
    model: &TurnTimelineModel,
    table_mode: bool,
    show_ribbon: bool,
    lane_disclosures: &HashMap<TimelineLane, (DisclosureFrame, MeasuredHeight)>,
    on_toggle_table: Handler,
    a: &AgentTheme,
) -> AnyElement {
    let tl = &a.timeline;
    let title = if model.live {
        t("agent.timeline.soFar")
    } else {
        t("agent.timeline.whereTimeWent")
    };
    let toggle_bg = if table_mode {
        tl.lane_track
    } else {
        Rgba {
            r: 0.,
            g: 0.,
            b: 0.,
            a: 0.,
        }
    };
    let hover_bg = tl.lane_track;

    let top_bar = h_flex()
        .w_full()
        .mb(px(visuals::spacing().inline))
        .gap(px(visuals::spacing().content))
        .items_center()
        .child(
            div()
                .text_size(px(visuals::labels().note))
                .text_color(a.text_subtle)
                .child(title),
        )
        .when(show_ribbon, |bar| bar.child(render_ribbon(model, tl, None)))
        .child(div().flex_1())
        .child(
            div()
                .id(SharedString::from(format!(
                    "turn-timeline-table-btn:{row_id}"
                )))
                .debug_selector(|| "agent-turn-timeline-table-toggle".into())
                .px(px(visuals::spacing().control))
                .py(px(visuals::spacing().micro))
                .rounded(px(visuals::tools().row_radius))
                .bg(toggle_bg)
                .text_size(px(visuals::labels().note))
                .text_color(a.text_muted)
                .cursor(theme::navigation_cursor())
                .hover(move |s| s.bg(hover_bg))
                .on_click(move |_, window, cx| on_toggle_table(window, cx))
                .child(t("agent.timeline.table")),
        );

    let body = if table_mode {
        render_table(model, a)
    } else {
        render_swimlanes(row_id, model, lane_disclosures, a)
    };

    // Borderless quiet surface matching expanded Bash/tool detail cards (`tool_card_surface`),
    // aligned strictly to `[CONTENT_INSET, W - CONTENT_INSET]` with unified `CARD_RADIUS`.
    v_flex()
        .debug_selector(|| "agent-turn-timeline-card".into())
        .mx(px(
            visuals::tools().outer_margin + visuals::tools().row_padding
        ))
        .mt(px(visuals::spacing().tight))
        .mb(px(visuals::spacing().normal))
        .px(px(visuals::tools().card_inset))
        .pt(px(visuals::spacing().content))
        .pb(px(visuals::spacing().normal))
        .rounded(px(visuals::tools().card_radius))
        .bg(tl.surface)
        .child(top_bar)
        .child(body)
        .into_any_element()
}

fn render_swimlanes(
    row_id: &str,
    model: &TurnTimelineModel,
    lane_disclosures: &HashMap<TimelineLane, (DisclosureFrame, MeasuredHeight)>,
    a: &AgentTheme,
) -> AnyElement {
    let span = model.span_ms.max(1.);
    let now_ratio = (model.total_ms / span).clamp(0., 1.) as f32;

    let mut rows = v_flex().w_full().min_w_0();
    for (idx, lane) in model.lanes.iter().enumerate() {
        let row_el = render_lane_row(row_id, idx == 0, lane, model, span, now_ratio, a);
        let framed = match lane_disclosures.get(&lane.lane) {
            Some((frame, height)) if frame.animating => {
                disclosure_reveal(row_el, *frame, height.clone())
            }
            _ => row_el,
        };
        rows = rows.child(framed);
    }

    let axis = render_axis(&model.ticks_ms, span, a);

    v_flex()
        .debug_selector(|| "agent-turn-timeline-chart".into())
        .w_full()
        .min_w_0()
        .child(rows)
        .child(axis)
        .into_any_element()
}

fn render_lane_row(
    row_id: &str,
    first_lane: bool,
    lane: &LaneSummary,
    model: &TurnTimelineModel,
    span: f64,
    now_ratio: f32,
    a: &AgentTheme,
) -> AnyElement {
    let tl = &a.timeline;
    let color = lane_color(lane.lane, tl);
    let sum_text = if lane.total_ms > 0. {
        format_timeline_duration(lane.total_ms)
    } else {
        "—".to_owned()
    };

    let label_col = h_flex()
        .w(px(visuals::tools().lane_label))
        .flex_none()
        .items_center()
        .gap(px(visuals::spacing().control))
        .pr(px(visuals::spacing().section))
        .child(
            div()
                .size(px(10.))
                .flex_none()
                .rounded(px(visuals::corners().marker))
                .bg(color),
        )
        .child(
            div()
                .text_size(px(visuals::labels().meta))
                .text_color(a.text_muted)
                .whitespace_nowrap()
                .child(t(lane.lane.label_key())),
        )
        .child(div().flex_1())
        .child(
            div()
                .text_size(px(visuals::labels().note))
                .text_color(a.text_subtle)
                .whitespace_nowrap()
                .child(sum_text),
        );

    // Track column: subtle lane bar, vertical grid ticks, proportional segments,
    // failure ✕ markers, and optional live `now` playhead.
    let mut track = div()
        .relative()
        .flex_1()
        .min_w_0()
        .h(px(visuals::tools().lane_height))
        .when(first_lane, |d| {
            d.debug_selector(|| "agent-turn-timeline-track".into())
        });

    // Vertical grid hairlines.
    for tick in &model.ticks_ms {
        let ratio = (*tick / span).clamp(0., 1.) as f32;
        track = track.child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(ratio))
                .w(px(1.))
                .bg(tl.grid),
        );
    }

    // Centered soft lane background rail (`10px`).
    track = track.child(
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(px((visuals::tools().lane_height
                - visuals::tools().track_height)
                / 2.))
            .h(px(visuals::tools().track_height))
            .rounded(px(visuals::corners().marker))
            .bg(tl.lane_track),
    );

    // Colored step segments with interactive hover + rich tooltip.
    for (idx, seg) in lane.segments.iter().enumerate() {
        let left_ratio = (seg.start_ms / span).clamp(0., 1.) as f32;
        let width_ratio =
            ((seg.end_ms - seg.start_ms) / span).clamp(0., 1. - left_ratio as f64) as f32;
        let tip_text = format_segment_tooltip(seg);
        let seg_id =
            SharedString::from(format!("turn-timeline-seg:{row_id}:{:?}:{idx}", lane.lane));

        track = track.child(
            div()
                .id(seg_id)
                .absolute()
                .left(relative(left_ratio))
                .w(relative(width_ratio))
                .min_w(px(3.))
                .top(px((visuals::tools().lane_height
                    - visuals::tools().track_height)
                    / 2.))
                .h(px(visuals::tools().track_height))
                .rounded(px(visuals::corners().marker))
                .bg(color)
                .cursor(theme::navigation_cursor())
                .hover(|s| s.opacity(0.82))
                .tooltip(tooltip(tip_text)),
        );

        if seg.failed.is_some() && !seg.running {
            let mid_ratio = (((seg.start_ms + seg.end_ms) / 2.) / span).clamp(0., 1.) as f32;
            track = track.child(
                div()
                    .absolute()
                    .left(relative(mid_ratio))
                    .top(px(-2.))
                    .ml(px(-visuals::spacing().tight))
                    .text_size(px(visuals::labels().micro))
                    .line_height(px(visuals::lines().micro))
                    .text_color(tl.critical)
                    .child("✕"),
            );
        }
    }

    if model.live {
        track = track.child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(now_ratio))
                .w(px(1.5))
                .bg(tl.now_line),
        );
    }

    h_flex()
        .w_full()
        .h(px(visuals::tools().lane_height))
        .items_center()
        .child(label_col)
        .child(track)
        .into_any_element()
}

fn render_axis(ticks_ms: &[f64], span: f64, a: &AgentTheme) -> AnyElement {
    let mut ticks = div().relative().flex_1().min_w_0().h(px(18.));
    let last_idx = ticks_ms.len().saturating_sub(1);
    for (idx, tick) in ticks_ms.iter().enumerate() {
        let ratio = (*tick / span).clamp(0., 1.) as f32;
        let label = format_axis_tick(*tick);
        let item = div()
            .absolute()
            .top(px(2.))
            .text_size(px(visuals::labels().small))
            .line_height(px(visuals::lines().tag))
            .text_color(a.text_subtle)
            .whitespace_nowrap()
            .child(label);
        let positioned = if idx == 0 {
            item.left_0()
        } else if idx == last_idx && ratio > 0.92 {
            item.right_0()
        } else {
            item.left(relative(ratio))
                .ml(px(-visuals::spacing().content))
        };
        ticks = ticks.child(positioned);
    }
    h_flex()
        .w_full()
        .h(px(18.))
        .child(div().w(px(visuals::tools().lane_label)).flex_none())
        .child(ticks)
        .into_any_element()
}

fn render_table(model: &TurnTimelineModel, a: &AgentTheme) -> AnyElement {
    let tl = &a.timeline;
    let header = h_flex()
        .w_full()
        .pb(px(visuals::spacing().tight))
        .border_b_1()
        .border_color(tl.grid)
        .text_size(px(visuals::labels().note))
        .font_weight(FontWeight::MEDIUM)
        .text_color(a.text_subtle)
        .child(div().flex_1().child(t("agent.timeline.col.kind")))
        .child(
            div()
                .w(px(64.))
                .text_right()
                .child(t("agent.timeline.col.steps")),
        )
        .child(
            div()
                .w(px(82.))
                .text_right()
                .child(t("agent.timeline.col.time")),
        )
        .child(
            div()
                .w(px(64.))
                .text_right()
                .child(t("agent.timeline.col.share")),
        );

    let mut table = v_flex()
        .debug_selector(|| "agent-turn-timeline-table".into())
        .w_full()
        .child(header);
    let last_idx = model.lanes.len().saturating_sub(1);
    for (idx, lane) in model.lanes.iter().enumerate() {
        let color = lane_color(lane.lane, tl);
        let time_str = if lane.total_ms > 0. {
            format_timeline_duration(lane.total_ms)
        } else {
            "—".to_owned()
        };
        table = table.child(
            h_flex()
                .w_full()
                .py(px(visuals::spacing().tight))
                .when(idx < last_idx, |d| d.border_b_1().border_color(tl.grid))
                .items_center()
                .text_size(px(visuals::labels().meta))
                .text_color(a.text_muted)
                .child(
                    h_flex()
                        .flex_1()
                        .items_center()
                        .gap(px(visuals::spacing().control))
                        .child(
                            div()
                                .size(px(8.))
                                .rounded(px(visuals::corners().marker))
                                .bg(color),
                        )
                        .child(t(lane.lane.label_key())),
                )
                .child(
                    div()
                        .w(px(64.))
                        .text_right()
                        .child(lane.step_count.to_string()),
                )
                .child(div().w(px(82.)).text_right().child(time_str))
                .child(
                    div()
                        .w(px(64.))
                        .text_right()
                        .text_color(a.text_subtle)
                        .child(format!("{}%", lane.share_pct)),
                ),
        );
    }
    table.into_any_element()
}

fn format_segment_tooltip(seg: &TimelineSegment) -> String {
    let dur = format_timeline_duration(seg.duration_ms());
    let status_suffix = if seg.running {
        " · running".to_owned()
    } else if let Some(fail) = &seg.failed {
        format!(" · failed ({fail})")
    } else {
        String::new()
    };
    let headline = format!("{dur}{status_suffix}");
    let subject = if seg.object.is_empty() {
        seg.verb.clone()
    } else {
        format!("{} {}", seg.verb, seg.object)
    };
    let range = format!(
        "from {} to {}",
        format_timeline_duration(seg.start_ms),
        format_timeline_duration(seg.end_ms)
    );
    format!("{headline}\n{subject}\n{range}")
}
