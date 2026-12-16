//! Leading 16×16 mark for left-sidebar cards (`ade-card-marks/v1.html`), in
//! one quiet ink so the list reads as names, not as a column of brand
//! colours (which Agent it is still shows in the mark's shape):
//! - Single-session cards draw the Agent's one-colour glyph.
//! - Multi-session cards follow the experimental `LeftSidebarCardMark` flag:
//!   - Scheme D (`Minimap`, default): a `16×13` framed split minimap whose
//!     cells mirror the card's live `Arrangement` tree.
//!   - Scheme A (`Badge`): active session's 15px Agent mark nudged to
//!     `(-1, -1)` with an `11×9` miniature split badge (1.5px row-bg cutout
//!     halo) tucked in the bottom-right corner and the focused pane highlighted.
use super::ROW_MARK;
use crate::theme::visuals;
use crate::{
    app::sessions::{Arrangement, Card, Sessions},
    features::{agent_bench::Axis, settings::LeftSidebarCardMark},
    theme::{self, Theme},
    ui::{
        agent_brand_mark::{LauncherIdentity, monochrome_mark},
        components::Icon,
    },
};
use gpui::{prelude::*, *};
use gpui_kit::component::Sizable as _;

/// Main glyph size when Scheme A's corner split badge sits in front of it.
const BADGE_MAIN_GLYPH: f32 = 15.;
/// Inner grid size of Scheme A's bottom-right split badge (`11×9px`).
const BADGE_INNER_W: f32 = 11.;
const BADGE_INNER_H: f32 = 9.;
/// Solid cutout ring around Scheme A's split badge (`box-shadow: 0 0 0 1.5px var(--row-bg)`).
const BADGE_HALO: f32 = 1.5;
/// Gap between miniature pane tiles inside Scheme A's split badge.
const BADGE_GAP: f32 = 1.;

/// Frame size of Scheme D's split minimap inside the 16×16 slot (`16×13px`).
const MINIMAP_W: f32 = 16.;
const MINIMAP_H: f32 = 13.;
const MINIMAP_TOP: f32 = 1.5;
/// Inner padding inside Scheme D's 1px border (`1 + 1.5 = 2.5px`, matching CSS
/// `box-shadow: inset` + `padding: 2.5px` so the inner grid stays `11×8px`).
const MINIMAP_PAD: f32 = 1.5;
const MINIMAP_GAP: f32 = 1.5;

/// Renders a card's leading 16×16 mark slot so every row's title starts on
/// the same vertical line regardless of how many panes the card holds.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_card_mark(
    s: &Sessions,
    card: &Card,
    style: LeftSidebarCardMark,
    selected: bool,
    row_group: SharedString,
    ghost: bool,
    t: &Theme,
    cx: &App,
) -> AnyElement {
    let front = s.focused(card).or(card.sessions.first());
    if card.sessions.len() <= 1 {
        let key = front.and_then(|c| s.icon_key(c, cx));
        return div()
            .relative()
            .size(px(ROW_MARK))
            .flex_shrink_0()
            .child(row_glyph(key.as_deref(), ROW_MARK, t))
            .into_any_element();
    }

    let layout = card.layout();
    match style {
        LeftSidebarCardMark::Badge => render_badge_mark(
            s,
            card,
            &layout,
            front.map(|c| c.id.as_str()),
            selected,
            row_group,
            ghost,
            t,
            cx,
        ),
        LeftSidebarCardMark::Minimap => render_minimap_mark(card, &layout, ghost, t),
    }
}

/// Scheme A (`ade-card-marks/v1.html`): active Agent mark + bottom-right split
/// badge with a solid row-background cutout ring and the focused pane lit.
#[allow(clippy::too_many_arguments)]
fn render_badge_mark(
    s: &Sessions,
    card: &Card,
    layout: &Arrangement,
    focused_id: Option<&str>,
    selected: bool,
    row_group: SharedString,
    ghost: bool,
    t: &Theme,
    cx: &App,
) -> AnyElement {
    let front_key = focused_id
        .and_then(|id| card.sessions.iter().find(|c| c.id == id))
        .or_else(|| card.sessions.first())
        .and_then(|c| s.icon_key(c, cx));
    let rest_bg = theme::sidebar_nav_row_bg(selected, false, t);
    let hover_bg = theme::sidebar_nav_row_bg(selected, true, t);
    let active_tile = t.ink_secondary();
    let idle_tile = t.ink_faint();
    let badge_selector = format!("agent-sidebar-card-mark-badge-{}", card.id);

    let grid = render_split_tree(layout, BADGE_GAP, true, &|session_id| {
        let on = focused_id == Some(session_id);
        let cell_selector = format!("agent-sidebar-card-mark-badge-pane-{session_id}");
        let active_selector = format!("agent-sidebar-card-mark-badge-on-{session_id}");
        div()
            .rounded(px(visuals::corners().hairline))
            .bg(if on { active_tile } else { idle_tile })
            .when(!ghost, |d| d.debug_selector(move || cell_selector.clone()))
            .when(!ghost && on, |d| {
                d.child(
                    div()
                        .debug_selector(move || active_selector.clone())
                        .size_full(),
                )
            })
    });

    div()
        .relative()
        .size(px(ROW_MARK))
        .flex_shrink_0()
        .child(div().absolute().left(px(-1.)).top(px(-1.)).child(row_glyph(
            front_key.as_deref(),
            BADGE_MAIN_GLYPH,
            t,
        )))
        .child(
            div()
                .absolute()
                .right(px(-3. - BADGE_HALO))
                .bottom(px(-2. - BADGE_HALO))
                .p(px(BADGE_HALO))
                .rounded(px(visuals::corners().small))
                .bg(rest_bg)
                .group_hover(row_group, move |s| s.bg(hover_bg))
                .when(!ghost, |d| d.debug_selector(move || badge_selector.clone()))
                .child(
                    div()
                        .flex()
                        .w(px(BADGE_INNER_W))
                        .h(px(BADGE_INNER_H))
                        .child(grid),
                ),
        )
        .into_any_element()
}

/// Scheme D (`ade-card-marks/v1.html`): framed 16×13 miniature split map, its
/// pane cells in the faint ink inside a frame in the glyphs' ink.
fn render_minimap_mark(card: &Card, layout: &Arrangement, ghost: bool, t: &Theme) -> AnyElement {
    let map_selector = format!("agent-sidebar-card-mark-minimap-{}", card.id);
    let grid = render_split_tree(layout, MINIMAP_GAP, true, &|session_id| {
        let fill = t.ink_faint();
        let cell_selector = format!("agent-sidebar-card-mark-minimap-pane-{session_id}");
        div()
            .rounded(px(visuals::corners().track))
            .bg(fill)
            .when(!ghost, |d| d.debug_selector(move || cell_selector.clone()))
    });

    div()
        .relative()
        .size(px(ROW_MARK))
        .flex_shrink_0()
        .child(
            div()
                .absolute()
                .left_0()
                .top(px(MINIMAP_TOP))
                .flex()
                .w(px(MINIMAP_W))
                .h(px(MINIMAP_H))
                .rounded(px(visuals::corners().small))
                .border_1()
                .border_color(t.ink_tertiary())
                .p(px(MINIMAP_PAD))
                .when(!ghost, |d| d.debug_selector(move || map_selector.clone()))
                .child(grid),
        )
        .into_any_element()
}

/// Recursively renders a card's [`Arrangement`] split tree inside a miniature
/// box using equal flex shares at each split level so every pane stays crisp
/// and visible even at 11×9px.
fn render_split_tree(
    node: &Arrangement,
    gap: f32,
    is_root: bool,
    leaf: &impl Fn(&str) -> Div,
) -> AnyElement {
    match node {
        Arrangement::Pane { session } => {
            let cell = leaf(session).min_w_0().min_h_0();
            let cell = if is_root {
                cell.size_full()
            } else {
                cell.flex_1()
            };
            cell.into_any_element()
        }
        Arrangement::Split { axis, parts } => {
            let mut container = div()
                .flex()
                .items_stretch()
                .gap(px(gap))
                .min_w_0()
                .min_h_0();
            container = match axis {
                Axis::Horizontal => container.flex_row(),
                Axis::Vertical => container.flex_col(),
            };
            container = if is_root {
                container.size_full()
            } else {
                container.flex_1()
            };
            for part in parts {
                container = container.child(render_split_tree(&part.node, gap, false, leaf));
            }
            container.into_any_element()
        }
    }
}

/// Renders an inline Agent brand glyph at `size` (two-line metadata rows).
pub(super) fn inline_agent_glyph(key: Option<&str>, size: f32, t: &Theme) -> Div {
    row_glyph(key, size, t)
}

/// A row's Agent glyph at `size`, without a tile: the Agent's one-colour mark
/// in the tertiary ink, a quiet step below the title beside it.
fn row_glyph(key: Option<&str>, size: f32, t: &Theme) -> Div {
    let ink = t.ink_tertiary();
    let stroke = if size < 12. { 2. } else { 1.6 };
    let glyph = match key.map(LauncherIdentity::brand) {
        Some(LauncherIdentity::Brand(mark)) => {
            monochrome_mark(mark, t.dark, size, ink, t.sidebar).into_any_element()
        }
        Some(LauncherIdentity::Shell) => Icon::new("square-terminal")
            .with_size(px(size))
            .stroke(stroke)
            .color(ink)
            .into_any_element(),
        None => Icon::new("message-square")
            .with_size(px(size))
            .stroke(stroke)
            .color(ink)
            .into_any_element(),
    };
    div()
        .size(px(size))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(glyph)
}
