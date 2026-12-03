//! `.po-pane-edge-resize-handle` / `.desktop-terminal-splitter`: the hit lane
//! of a draggable boundary and its one-pixel painter, shared by the shell's
//! pane edges and the workbench splits.
//!
//! The lane is transparent and wider than what it paints. Its stroke rests
//! transparent (or [`rest`](ResizeHandle::rest)), takes
//! `--po-pane-resizer-hover-color` under the pointer and the active colour
//! with a 1px ring while dragged. A pane edge also paints the frame's own
//! hairline divider near the lane's start, the stroke beside it
//! (`.po-pane-edge-chrome`).
//!
//! The owner positions and sizes the lane (`Styled`) and runs the drag from
//! [`on_drag_start`](ResizeHandle::on_drag_start).
use crate::{
    theme,
    ui::{appearance::ActiveAppearance, native_surface},
};
use gpui::{prelude::*, *};
use gpui_kit::base::{Disableable, StyledExt as _};
use std::rc::Rc;

type DragStart = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ResizeHandle {
    id: ElementId,
    base: Stateful<Div>,
    style: StyleRefinement,
    axis: Axis,
    stroke: f32,
    divider: Option<Rgba>,
    divider_at: f32,
    divider_width: f32,
    divider_selector: Option<&'static str>,
    rest: Option<Rgba>,
    hover: Option<Rgba>,
    cursor: Option<CursorStyle>,
    resizing: bool,
    focused: bool,
    focus_ring: bool,
    disabled: bool,
    on_drag_start: Option<DragStart>,
}
impl ResizeHandle {
    /// The lane of a boundary between panes laid out along `axis`
    /// (`Horizontal`: side by side, so the lane is dragged left and right).
    pub fn new(id: impl Into<ElementId>, axis: Axis) -> Self {
        let id = id.into();
        Self {
            base: div().id(id.clone()),
            id,
            style: StyleRefinement::default(),
            axis,
            stroke: 0.,
            divider: None,
            divider_at: 0.,
            divider_width: theme::metric::SHELL_DIVIDER_WIDTH,
            divider_selector: None,
            rest: None,
            hover: None,
            cursor: None,
            resizing: false,
            focused: false,
            focus_ring: false,
            disabled: false,
            on_drag_start: None,
        }
    }
    /// The stroke's offset from the lane's start (default 0).
    pub fn stroke_at(mut self, offset: f32) -> Self {
        self.stroke = offset;
        self
    }
    /// The pane frame's own hairline edge, painted at the lane's start (or
    /// [`divider_at`](Self::divider_at)) whatever
    /// the state (`.po-pane-edge-chrome::before`).
    pub fn divider(mut self, color: Rgba) -> Self {
        self.divider = Some(color);
        self
    }
    /// The divider's offset from the lane's start (default 0).
    pub fn divider_at(mut self, offset: f32) -> Self {
        self.divider_at = offset;
        self
    }
    /// The divider's thickness in logical pixels (default `SHELL_DIVIDER_WIDTH`).
    pub fn divider_width(mut self, width: f32) -> Self {
        self.divider_width = width;
        self
    }
    /// Debug selector attached to the painted divider line.
    pub fn divider_selector(mut self, selector: &'static str) -> Self {
        self.divider_selector = Some(selector);
        self
    }
    /// The stroke at rest (default transparent).
    pub fn rest(mut self, color: Rgba) -> Self {
        self.rest = Some(color);
        self
    }
    /// The stroke under the pointer (default `--po-pane-resizer-hover-color`).
    pub fn hover(mut self, color: Rgba) -> Self {
        self.hover = Some(color);
        self
    }
    /// The pointer over the lane (default: resize along the axis).
    pub fn cursor(mut self, cursor: CursorStyle) -> Self {
        self.cursor = Some(cursor);
        self
    }
    /// Being dragged: the active colour and its ring. A lane being dragged
    /// stays grabbable even when disabled.
    pub fn resizing(mut self, resizing: bool) -> Self {
        self.resizing = resizing;
        self
    }
    /// Holding keyboard focus: the stroke shows as under the pointer
    /// (`:focus-visible`).
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }
    /// While focused, also a 2px focus ring inset in the lane
    /// (`.po-sidebar-resize-handle:focus-visible`: `outline: 2px solid
    /// var(--po-focus-ring)`, `outline-offset: -2px`). A collapsed pane's
    /// lane has none; only its line firms up.
    pub fn focus_ring(mut self) -> Self {
        self.focus_ring = true;
        self
    }
    /// A primary press on the lane starts the owner's drag.
    pub fn on_drag_start(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_drag_start = Some(Rc::new(handler));
        self
    }
}
/// Disabled: the stroke stays painted but the lane cannot be grabbed (a pane
/// that is closing, `onPointerDown` while collapsed).
impl Disableable for ResizeHandle {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}
impl Styled for ResizeHandle {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}
impl InteractiveElement for ResizeHandle {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}
impl StatefulInteractiveElement for ResizeHandle {}
impl RenderOnce for ResizeHandle {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.palette();
        let horizontal = self.axis == Axis::Horizontal;
        let grabbable = !self.disabled || self.resizing;
        let group = SharedString::from(format!("resize-handle-{}", self.id));
        let hover = self.hover.unwrap_or(t.pane_resizer_hover);
        // A `width` line across the lane at `offset` from its start.
        let line = move |offset: f32, width: f32| {
            div()
                .absolute()
                .when(horizontal, |d| {
                    d.top_0().bottom_0().left(px(offset)).w(px(width))
                })
                .when(!horizontal, |d| {
                    d.left_0().right_0().top(px(offset)).h(px(width))
                })
        };
        let cursor = self.cursor.unwrap_or(if horizontal {
            CursorStyle::ResizeLeftRight
        } else {
            CursorStyle::ResizeUpDown
        });
        self.base
            .group(group.clone())
            .when(grabbable, |d| {
                d.cursor(cursor)
                    // Transparent hit lane must receive pointer events over
                    // OS-native child WebViews without punching a visual hole
                    // into page content or hiding WebView2 on Windows.
                    .child(native_surface::pointer_passthrough(0.))
            })
            .when(self.resizing, |d| {
                // Shield all native child WebViews across the window while
                // dragging so fast pointer sweeps never stall or drop mouse-up.
                d.child(native_surface::drag_shield())
            })
            .when_some(self.on_drag_start.filter(|_| grabbable), |d, handler| {
                d.on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    handler(event, window, cx)
                })
            })
            .when(self.focused && self.focus_ring, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .border_2()
                        .border_color(t.focus_ring),
                )
            })
            .children(self.divider.map(|color| {
                line(self.divider_at, self.divider_width)
                    .when_some(self.divider_selector, |d, selector| {
                        d.debug_selector(move || selector.into())
                    })
                    .bg(color)
            }))
            .child(
                line(self.stroke, 1.)
                    .when_some(self.rest, |d, color| d.bg(color))
                    .when(self.resizing, |d| {
                        d.bg(t.pane_resizer_active).shadow(vec![BoxShadow {
                            inset: false,
                            color: t.pane_resizer_ring.into(),
                            offset: point(px(0.), px(0.)),
                            blur_radius: px(0.),
                            spread_radius: px(1.),
                        }])
                    })
                    .when(!self.resizing && self.focused, |d| d.bg(hover))
                    .when(!self.resizing && !self.disabled, |d| {
                        d.group_hover(group, move |s| s.bg(hover))
                    }),
            )
            .refine_style(&self.style)
    }
}
