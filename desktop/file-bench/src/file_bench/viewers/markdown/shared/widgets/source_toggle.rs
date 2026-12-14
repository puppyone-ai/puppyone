//! `.cm-md-html-source-toggle` (markdown-html-widget.css): the 26×24 "show
//! source" button in a rich block's toolbar, 6px inside its top right
//! corner, shown while the block is hovered, focused within or selected.
//! (`--po-shadow-sm` is not a product token, so it casts no shadow.)
use crate::{
    file_bench::engines::view::{command::Command, widget::CommandSender},
    theme::{Theme, mix},
};
use gpui::{prelude::*, *};

const WIDTH: f32 = 26.;
const HEIGHT: f32 = 24.;
const INSET: f32 = 6.;
const ICON: f32 = 13.;

/// Horizontal offset of the source toggle inside a block of `width`, clamped
/// at `0.` so narrow columns (`width < 32.`) never push the button past the
/// leading edge.
pub fn toggle_left(width: f32) -> f32 {
    (width - (INSET + WIDTH)).max(0.)
}

/// The toggle for a block of `width` in hover group `group`; `shown` keeps
/// it visible without the pointer (focus within, selected).
/// Floating source-view button in a block widget's top-right corner.
///
/// When `always_shown` is `true` (e.g. `focus_within || selected`), the button
/// stays visible and clickable unconditionally. When `always_shown` is `false`,
/// native GPUI `group_hover` on `group` toggles `Visibility::Hidden` ->
/// `Visibility::Visible` at the paint layer (zero entity state, zero `on_hover`
/// re-renders, and unclickable at rest because GPUI skips mouse listeners on
/// hidden subtrees).
pub fn source_toggle(
    id: ElementId,
    group: &'static str,
    width: f32,
    dark: bool,
    always_shown: bool,
    send: CommandSender,
    command: Command,
) -> Div {
    let t = Theme::new(dark);
    let clear = Rgba { a: 0., ..t.divider };
    let (hover_bg, hover_text) = (t.control_hover, t.text);
    let visible_label = format!("{group}-toggle:visible");
    let hidden_label = format!("{group}-toggle:hidden");
    let border_color = mix(t.divider, clear, 0.82);
    let bg_color = mix(
        t.panel_raised,
        Rgba {
            a: 0.,
            ..t.panel_raised
        },
        0.92,
    );
    let active_button = div()
        .id(id)
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.))
        .border_1()
        .border_color(border_color)
        .bg(bg_color)
        .text_color(t.muted)
        .cursor(crate::theme::clickable_cursor())
        .hover(move |s| s.bg(hover_bg).text_color(hover_text))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            send(command.clone(), window, cx);
        })
        .child(
            div()
                .debug_selector(move || visible_label.clone())
                .flex()
                .items_center()
                .justify_center()
                .child(
                    svg()
                        .path("icons/editor-mode-source.svg")
                        .size(px(ICON))
                        .text_color(t.muted),
                ),
        );
    let slot = div()
        .debug_selector(|| group.to_owned())
        .absolute()
        .top(px(INSET))
        .left(px(toggle_left(width)))
        .w(px(WIDTH))
        .h(px(HEIGHT));
    if always_shown {
        slot.child(active_button)
    } else {
        slot.child(
            div()
                .size_full()
                .visible()
                .group_hover(group, |s| s.invisible())
                .child(div().debug_selector(move || hidden_label.clone()).size_full()),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .invisible()
                .group_hover(group, |s| s.visible())
                .child(active_button),
        )
    }
}

#[cfg(test)]
mod unit_tests {
    use super::toggle_left;
    use core::prelude::v1::test;

    #[test]
    fn narrow_block_widths_clamp_toggle_left_to_zero() {
        assert_eq!(toggle_left(0.), 0.);
        assert_eq!(toggle_left(16.), 0.);
        assert_eq!(toggle_left(31.75), 0.);
        assert_eq!(toggle_left(32.), 0.);
        assert_eq!(toggle_left(100.), 68.);
    }
}
