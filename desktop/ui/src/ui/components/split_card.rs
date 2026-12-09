//! `.desktop-editor-file-split-card` (`EditorPaneShell`'s `FILE_SPLIT_CARDS`,
//! `desktop-editor-split-view.css`): one of the four cards a single dragged
//! file shows over an editor pane. A raised panel with a dashed inner frame,
//! its 20px glyph and label; the card the pointer is over takes the accent.
//! The caller hit-tests the same frame it places the card at.
use super::Icon;
use crate::{theme, ui::appearance::ActiveAppearance};
use gpui::{prelude::*, *};
use gpui_kit::component::Sizable as _;

#[derive(IntoElement)]
pub struct SplitDropCard {
    icon: &'static str,
    label: SharedString,
    row: bool,
    active: bool,
    /// The card's frame in its pane, and the pane's width (CSS percentages
    /// in padding resolve against it).
    frame: Bounds<Pixels>,
    pane_width: f32,
}
impl SplitDropCard {
    /// A card at `frame` inside a pane `pane_width` wide.
    pub fn new(
        icon: &'static str,
        label: impl Into<SharedString>,
        frame: Bounds<Pixels>,
        pane_width: f32,
    ) -> Self {
        Self {
            icon,
            label: label.into(),
            row: false,
            active: false,
            frame,
            pane_width,
        }
    }
    /// Top and bottom cards lay glyph and label in a row.
    pub fn row(mut self, row: bool) -> Self {
        self.row = row;
        self
    }
    /// The pointer is over this card: releasing splits here.
    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }
}
impl RenderOnce for SplitDropCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.palette();
        let (ink, edge, fill) = if self.active {
            (t.accent, t.accent, theme::mix(t.accent, t.panel, 0.08))
        } else {
            (t.muted, t.border, t.panel)
        };
        let height = f32::from(self.frame.size.height);
        // `::before`: 8px in; a row card's block inset is min(8px, 15%).
        let (dash_x, dash_y) = if self.row {
            (8., (0.15 * height).min(8.))
        } else {
            (8., 8.)
        };
        let label = div().min_w_0().child(self.label);
        div()
            .absolute()
            .left(self.frame.origin.x)
            .top(self.frame.origin.y)
            .w(self.frame.size.width)
            .h(self.frame.size.height)
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .border_1()
            .border_color(edge)
            .rounded(px(16.))
            .bg(fill)
            .shadow(vec![BoxShadow {
                color: theme::alpha(t.text, 0.14).into(),
                offset: point(px(0.), px(8.)),
                blur_radius: px(28.),
                spread_radius: px(0.),
                inset: false,
            }])
            .text_color(ink)
            .text_size(px(theme::ty().ui.meta))
            .line_height(relative(1.5))
            .when(self.row, |d| {
                d.flex_row()
                    .gap(px(8.))
                    .px(px((0.02 * self.pane_width).min(12.)))
            })
            .when(!self.row, |d| {
                d.flex_col()
                    .gap(px(12.))
                    .p(px((0.03 * self.pane_width).min(20.)))
                    .text_center()
            })
            .child(
                div()
                    .absolute()
                    .left(px(dash_x))
                    .right(px(dash_x))
                    .top(px(dash_y))
                    .bottom(px(dash_y))
                    .border_1()
                    .border_dashed()
                    .border_color(edge)
                    .rounded(px(10.)),
            )
            .child(
                Icon::new(self.icon)
                    .with_size(px(20.))
                    .color(ink)
                    .flex_shrink_0(),
            )
            .child(if self.row {
                label.text_ellipsis().whitespace_nowrap()
            } else {
                label
            })
    }
}
