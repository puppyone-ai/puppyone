//! Single-tree Taffy unfold container for streaming assistant messages
//! (Scheme B: whole paragraphs commit intact via `ParagraphGate` and unroll
//! vertically via [`ParagraphUnfold`] with a subtle canvas-matched soft edge).
use crate::features::chat_session::domain::stream_presentation::ParagraphUnfold;
use crate::theme;
use gpui::{prelude::*, *};
use std::cell::RefCell;
use std::rc::Rc;

/// Height (px) of the subtle bottom veil that softens the advancing clip line
/// so emerging text never looks abruptly sliced in half.
const UNFOLD_VEIL_HEIGHT: f32 = 22.0;

/// Wraps a streaming Markdown body in a single-tree Taffy reveal container:
/// - **Settled / resizing (`visible_height == None`)**: normal flow `width: 100%;
///   height: auto`, updating the measured natural height on every prepaint so
///   the next released paragraph unfolds seamlessly from the current height.
/// - **Unfolding (`visible_height == Some(h)`)**: `child` lays out at **100%
///   final width** inside an absolute stretch container while the outer frame
///   smoothly unfolds to `h` under `window.with_content_mask`.
pub(super) fn stream_unfold(
    child: AnyElement,
    state: Rc<RefCell<ParagraphUnfold>>,
    veil_color: Option<Rgba>,
) -> AnyElement {
    StreamUnfoldElement {
        child,
        state,
        veil_color,
    }
    .into_any_element()
}

struct StreamUnfoldElement {
    child: AnyElement,
    state: Rc<RefCell<ParagraphUnfold>>,
    veil_color: Option<Rgba>,
}

struct StreamUnfoldLayout {
    inner_layout_id: Option<LayoutId>,
    veil_opacity: f32,
}

impl IntoElement for StreamUnfoldElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for StreamUnfoldElement {
    type RequestLayoutState = StreamUnfoldLayout;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let child_layout_id = self.child.request_layout(window, cx);
        let (visible_height, veil_opacity) = {
            let s = self.state.borrow();
            (s.visible_height(), s.veil_opacity())
        };
        let Some(visible_h) = visible_height else {
            let style = Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                align_items: Some(AlignItems::Stretch),
                size: size(Length::Definite(DefiniteLength::Fraction(1.)), Length::Auto),
                min_size: size(px(0.).into(), Length::Auto),
                ..Default::default()
            };
            let layout_id = window.request_layout(style, [child_layout_id], cx);
            return (
                layout_id,
                StreamUnfoldLayout {
                    inner_layout_id: None,
                    veil_opacity: 0.0,
                },
            );
        };

        // Keep `child` inside the same Taffy layout tree at 100% parent width
        // and natural height so flex tracks, code blocks, and tables never
        // shrink-wrap or reflow while unfolding.
        let inner_style = Style {
            position: Position::Absolute,
            inset: Edges {
                top: px(0.).into(),
                left: px(0.).into(),
                right: Length::Auto,
                bottom: Length::Auto,
            },
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            align_items: Some(AlignItems::Stretch),
            size: size(Length::Definite(DefiniteLength::Fraction(1.)), Length::Auto),
            min_size: size(px(0.).into(), Length::Auto),
            ..Default::default()
        };
        let inner_layout_id = window.request_layout(inner_style, [child_layout_id], cx);

        let outer_style = Style {
            position: Position::Relative,
            display: Display::Flex,
            flex_direction: FlexDirection::Column,
            align_items: Some(AlignItems::Stretch),
            size: size(
                Length::Definite(DefiniteLength::Fraction(1.)),
                px(visible_h.max(0.0)).into(),
            ),
            min_size: size(px(0.).into(), Length::Auto),
            overflow: Point::new(Overflow::Hidden, Overflow::Hidden),
            ..Default::default()
        };
        let outer_layout_id = window.request_layout(outer_style, [inner_layout_id], cx);
        (
            outer_layout_id,
            StreamUnfoldLayout {
                inner_layout_id: Some(inner_layout_id),
                veil_opacity,
            },
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(inner_id) = state.inner_layout_id {
            let inner_bounds = window.layout_bounds(inner_id);
            let measured = f32::from(inner_bounds.size.height);
            self.state.borrow_mut().record_measured(measured);
            let mask_bounds = bounds.intersect(&window.content_mask().bounds);
            window.with_content_mask(
                Some(ContentMask {
                    bounds: mask_bounds,
                }),
                |window| {
                    self.child.prepaint(window, cx);
                },
            );
        } else {
            let settled_h = f32::from(bounds.size.height);
            self.state.borrow_mut().record_measured(settled_h);
            self.child.prepaint(window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if state.inner_layout_id.is_some() {
            let mask_bounds = bounds.intersect(&window.content_mask().bounds);
            window.with_content_mask(
                Some(ContentMask {
                    bounds: mask_bounds,
                }),
                |window| {
                    self.child.paint(window, cx);
                    if let Some(canvas_color) = self.veil_color
                        && state.veil_opacity > 0.01
                    {
                        let h = f32::from(bounds.size.height);
                        let veil_h = h.min(UNFOLD_VEIL_HEIGHT);
                        if veil_h > 2.0 {
                            let scale = window.scale_factor();
                            let bottom = f32::from(bounds.bottom());
                            let top = bottom - veil_h;
                            let mid = ((top + veil_h * 0.56) * scale).round() / scale;
                            let left = bounds.origin.x;
                            let width = bounds.size.width;
                            let opacity = state.veil_opacity;
                            let band = |from: f32, to: f32, y0: f32, y1: f32| {
                                fill(
                                    Bounds::new(point(left, px(y0)), size(width, px(y1 - y0))),
                                    linear_gradient(
                                        180.,
                                        linear_color_stop(
                                            theme::alpha(canvas_color, from * opacity),
                                            0.,
                                        ),
                                        linear_color_stop(
                                            theme::alpha(canvas_color, to * opacity),
                                            1.,
                                        ),
                                    ),
                                )
                            };
                            window.paint_quad(band(0., 0.72, top, mid));
                            window.paint_quad(band(0.72, 1., mid, bottom));
                        }
                    }
                },
            );
        } else {
            self.child.paint(window, cx);
        }
    }
}
