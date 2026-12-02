//! Cross-platform title bar layout frame used by `app::header::TitleBar`.
//!
//! - macOS (`WindowControlsSide::Leading`): preserves the exact traffic-light
//!   leading inset and unchanged layout.
//! - Windows (`WindowControlsSide::Trailing`, `native_nonclient_window_controls`):
//!   places the compact application menu on the leading edge, lets GPUI's
//!   `WindowControlArea::Drag` (`HTCAPTION`) flow natively to `DefWindowProcW`
//!   for smooth dragging, Aero Snap, double-click maximize/restore toggling,
//!   and right-click Win32 system menus, and mounts flush 46×40px trailing
//!   caption buttons (hidden automatically in fullscreen).
//! - Linux CSD (`WindowControlsSide::Trailing`, `!native_nonclient_window_controls`):
//!   handles drag/double-click/right-click window menu explicitly and hides
//!   trailing caption buttons automatically under server-side decorations.
use super::{app_menu, window_controls};
use crate::{
    app::header::TitleBarLivery,
    platform::conventions::{Conventions, WindowControlsSide},
    theme::metric,
    ui::{
        appearance::ActiveAppearance,
        livery::{LiverySurface, livery_plate},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::base::h_flex;

/// Leading inset from `rail` (the pane's left edge in window coordinates):
/// keeps macOS traffic lights clear and matches the normal Header on every OS.
pub fn leading_inset(rail: f32) -> f32 {
    match Conventions::current().window_controls_side {
        WindowControlsSide::Leading => {
            (metric::TITLEBAR_NATIVE_CONTROLS_INSET + metric::TITLEBAR_CONTENT_START - rail)
                .max(metric::TITLEBAR_CONTENT_START)
        }
        WindowControlsSide::Trailing => metric::TITLEBAR_TRAILING_CONTROLS_LEADING_START,
    }
}

/// Empty title-bar space that moves, zooms and opens the window menu.
pub fn drag_area(id: &'static str) -> Stateful<Div> {
    let conventions = Conventions::current();
    div()
        .id(id)
        .window_control_area(WindowControlArea::Drag)
        .cursor(CursorStyle::Arrow)
        .h_full()
        // On Windows, leaving `WindowControlArea::Drag` (`HTCAPTION`) free of
        // mouse-down handlers lets `DefWindowProcW` handle native window drag,
        // Aero Snap, double-click maximize/restore toggle, and right-click
        // system window menus.
        .when(!conventions.native_nonclient_window_controls, |d| {
            d.on_mouse_down(MouseButton::Left, |e, window, _| {
                if e.click_count == 2 {
                    window.zoom_window();
                } else {
                    window.start_window_move();
                }
            })
            .on_mouse_down(MouseButton::Right, |e, window, _| {
                window.show_window_menu(e.position);
            })
        })
}

/// Composes the title bar frame around `leading`, optional `tabs`, optional
/// collaborating `members`, and `actions`. When `livery` is set, paints the
/// Space livery full-bleed behind frosted solid-tinted decal plates.
#[allow(clippy::too_many_arguments)]
pub(in crate::app) fn render_frame(
    leading: Vec<AnyElement>,
    tabs: Option<AnyElement>,
    members: Option<AnyElement>,
    actions: Vec<AnyElement>,
    livery: Option<TitleBarLivery>,
    transparent: bool,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let t = cx.palette();
    let in_window_menu = app_menu::render(cx);
    let trailing_controls = window_controls::render(window, cx);
    let has_trailing_controls = trailing_controls.is_some();
    let has_livery = livery.is_some() && !transparent;
    let plate = has_livery.then(|| livery_plate(t.dark));

    let with_tabs = tabs.is_some();
    let drag = drag_area("header-drag")
        .when(!with_tabs, |d| d.flex_1())
        .when(with_tabs, |d| {
            d.w(px(metric::TITLEBAR_DRAG_MIN_WIDTH)).flex_shrink_0()
        })
        .min_w(px(metric::TITLEBAR_DRAG_MIN_WIDTH));

    let has_leading = in_window_menu.is_some() || !leading.is_empty();
    let leading_cluster: AnyElement = if let Some(plate) = plate.as_ref().filter(|_| has_leading) {
        h_flex()
            .h(px(26.))
            .min_w_0()
            .px(px(3.))
            .gap(px(2.))
            .items_center()
            .rounded(px(7.))
            .bg(plate.bg)
            .border(px(0.5))
            .border_color(plate.edge)
            .shadow(plate.shadow.clone())
            .children(in_window_menu)
            .children(leading)
            .into_any_element()
    } else {
        h_flex()
            .h_full()
            .min_w_0()
            .gap(px(2.))
            .children(in_window_menu)
            .children(leading)
            .into_any_element()
    };

    let has_actions = !actions.is_empty();
    let actions_cluster: Option<AnyElement> = if !has_actions {
        None
    } else if let Some(plate) = plate.as_ref() {
        Some(
            h_flex()
                .h(px(26.))
                .px(px(4.))
                .gap(px(2.))
                .items_center()
                .rounded(px(7.))
                .bg(plate.bg)
                .border(px(0.5))
                .border_color(plate.edge)
                .shadow(plate.shadow.clone())
                .children(actions)
                .into_any_element(),
        )
    } else {
        Some(
            h_flex()
                .h_full()
                .gap(px(2.))
                .items_center()
                .children(actions)
                .into_any_element(),
        )
    };

    let livery_backdrop = livery.filter(|_| !transparent).map(|livery| {
        div()
            .debug_selector(|| "header-livery".into())
            .absolute()
            .inset_0()
            .child(
                LiverySurface::new(livery.spec)
                    .members(livery.members)
                    .activity_buckets(livery.activity_buckets)
                    .free_span_ratio(0.30, 0.72)
                    .twinkle(true),
            )
    });

    let bottom_divider = if has_livery {
        if t.dark {
            Rgba { r: 1., g: 1., b: 1., a: 0.12 }
        } else {
            Rgba { r: 0., g: 0., b: 0., a: 0.16 }
        }
    } else {
        t.shell_divider
    };

    div()
        .relative()
        .size_full()
        .flex()
        .items_center()
        .map(|mut d| {
            d.style().border_widths.bottom = Some(px(metric::SHELL_DIVIDER_WIDTH).into());
            d
        })
        .when(!transparent && !has_livery, |d| {
            d.bg(t.header).border_color(bottom_divider)
        })
        .when(has_livery, |d| d.border_color(bottom_divider))
        .when(transparent, |d| d.border_color(transparent_black()))
        .children(livery_backdrop)
        .child(
            h_flex()
                .relative()
                .h_full()
                .min_w_0()
                .items_center()
                .pl(px(leading_inset(0.)))
                .child(leading_cluster),
        )
        .when_some(tabs, |d, tabs| {
            let content = if let Some(plate) = plate.as_ref() {
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .py(px(4.))
                    .child(
                        div()
                            .size_full()
                            .rounded(px(7.))
                            .bg(plate.bg)
                            .border(px(0.5))
                            .border_color(plate.edge)
                            .shadow(plate.shadow.clone())
                            .child(tabs),
                    )
            } else {
                div().relative().flex_1().min_w_0().h_full().child(tabs)
            };
            d.child(content)
        })
        .child(drag.relative())
        .child(
            h_flex()
                .relative()
                .h_full()
                .items_center()
                .gap(px(if has_livery { 6. } else { 2. }))
                .pr(px(if has_trailing_controls {
                    metric::TITLEBAR_CAPTION_ACTIONS_GAP
                } else {
                    metric::TITLEBAR_CONTENT_END
                }))
                .children(members)
                .children(actions_cluster),
        )
        .children(trailing_controls)
}
