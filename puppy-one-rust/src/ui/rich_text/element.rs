//! Selectable rich inline text GPUI element (`RichText`).
use super::geometry::{project_run_range, selection_fragments};
use super::selection::DocumentSelection;
use gpui::{prelude::*, *};
use gpui_kit::base::{
    TextSelection, TextSelectionHandle, TextSelectionRegistration, TextSelectionRun,
};
use std::{cell::RefCell, ops::Range, rc::Rc};

pub struct RichText {
    id: ElementId,
    order: u64,
    row_index: usize,
    host: Option<DocumentSelection>,
    join_before: &'static str,
    text: SharedString,
    styled: StyledText,
    style: TextStyleRefinement,
    links: Vec<(Range<usize>, SharedString)>,
    selection: Option<Hsla>,
}

struct StandaloneRichTextState {
    handle: TextSelectionHandle,
    layout: Rc<RefCell<Option<(SharedString, TextLayout)>>>,
    _refresh: Subscription,
}

enum RichTextRequestInner {
    Hosted,
    Standalone(Rc<StandaloneRichTextState>),
}

pub struct RichTextRequestState(RichTextRequestInner);

pub struct RichTextPrepaintState {
    hitbox: Hitbox,
    run_index: Option<usize>,
}

impl RichText {
    pub fn new(
        id: impl Into<ElementId>,
        text: SharedString,
        runs: Vec<TextRun>,
        style: TextStyleRefinement,
    ) -> Self {
        Self {
            id: id.into(),
            order: 0,
            row_index: 0,
            host: None,
            join_before: "\n",
            styled: StyledText::new(text.clone()).with_runs(runs),
            text,
            style,
            links: vec![],
            selection: None,
        }
    }

    /// Uniformly styled selectable text (for user bubbles, code blocks,
    /// activity prose, and tool output).
    pub fn plain(
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        font: Font,
        size: f32,
        line_height: f32,
        color: Rgba,
        white_space: WhiteSpace,
    ) -> Self {
        let text: SharedString = text.into();
        let style = TextStyleRefinement {
            font_family: Some(font.family.clone()),
            font_fallbacks: font.fallbacks.clone(),
            font_weight: Some(font.weight),
            font_style: Some(font.style),
            font_size: Some(px(size).into()),
            line_height: Some(px(line_height).into()),
            color: Some(color.into()),
            white_space: Some(white_space),
            ..Default::default()
        };
        let runs = if text.is_empty() {
            vec![]
        } else {
            vec![TextRun {
                len: text.len(),
                font,
                color: color.into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            }]
        };
        Self::new(id, text, runs, style)
    }

    pub fn document_order(mut self, order: u64) -> Self {
        self.order = order;
        self
    }

    pub fn with_host(mut self, host: DocumentSelection, row_index: usize) -> Self {
        self.host = Some(host);
        self.row_index = row_index;
        self
    }

    pub fn join_before(mut self, sep: &'static str) -> Self {
        self.join_before = sep;
        self
    }

    pub fn links(mut self, links: Vec<(Range<usize>, SharedString)>) -> Self {
        self.links = links;
        self
    }

    pub fn selection_color(mut self, color: Hsla) -> Self {
        self.selection = Some(color);
        self
    }

    fn link_at(&self, layout: &TextLayout, position: Point<Pixels>) -> Option<SharedString> {
        let index = layout.index_for_position(position).ok()?;
        self.links
            .iter()
            .find(|(range, _)| range.contains(&index))
            .map(|(_, url)| url.clone())
    }
}

impl IntoElement for RichText {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for RichText {
    type RequestLayoutState = RichTextRequestState;
    type PrepaintState = RichTextPrepaintState;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let req_state = if self.host.is_some() {
            RichTextRequestState(RichTextRequestInner::Hosted)
        } else {
            let text = self.text.clone();
            let state = window.with_element_state(
                global_id.expect("RichText has a stable id"),
                |retained: Option<Rc<StandaloneRichTextState>>, window| {
                    let state = retained.unwrap_or_else(|| {
                        let handle = TextSelectionHandle::new(text.to_string(), cx);
                        let layout_slot: Rc<RefCell<Option<(SharedString, TextLayout)>>> =
                            Rc::new(RefCell::new(None));
                        let handle_for_copy = handle.clone();
                        let slot_for_copy = layout_slot.clone();
                        handle.copy_with(
                            move |cx| {
                                let Some(points) =
                                    handle_for_copy.snapshot(cx).and_then(|s| s.window_points())
                                else {
                                    return String::new();
                                };
                                let guard = slot_for_copy.borrow();
                                let Some((ref text, ref layout)) = *guard else {
                                    return String::new();
                                };
                                project_run_range(text, layout, points.anchor(), points.cursor())
                                    .map(|r| text[r].to_owned())
                                    .unwrap_or_default()
                            },
                            cx,
                        );
                        let refresh = handle.refresh_window_on_change(window, cx);
                        Rc::new(StandaloneRichTextState {
                            handle,
                            layout: layout_slot,
                            _refresh: refresh,
                        })
                    });
                    (state.clone(), state)
                },
            );
            RichTextRequestState(RichTextRequestInner::Standalone(state))
        };
        let (layout_id, ()) = window.with_text_style(Some(self.style.clone()), |window| {
            self.styled
                .request_layout(global_id, inspector_id, window, cx)
        });
        (layout_id, req_state)
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        window.with_text_style(Some(self.style.clone()), |window| {
            self.styled
                .prepaint(global_id, inspector_id, bounds, &mut (), window, cx);
        });
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let layout = self.styled.layout().clone();
        let visible = bounds.intersect(&window.content_mask().bounds);
        let run_index = match (&self.host, &state.0) {
            (Some(host), RichTextRequestInner::Hosted) => Some(host.push_run(
                self.row_index,
                self.text.clone(),
                layout,
                visible,
                self.join_before,
            )),
            (_, RichTextRequestInner::Standalone(standalone)) => {
                *standalone.layout.borrow_mut() = Some((self.text.clone(), layout.clone()));
                standalone.handle.set_hit_test_runs(
                    &[TextSelectionRun::new(self.text.clone(), layout, visible)
                        .with_document_order(self.order)],
                    cx,
                );
                let registration = TextSelectionRegistration::new(hitbox.clone(), bounds)
                    .with_document_order(self.order)
                    .with_text_bounds(vec![visible])
                    .with_rendered_element(&standalone.handle, window, cx);
                standalone.handle.register(registration, window, cx);
                None
            }
            _ => None,
        };
        RichTextPrepaintState { hitbox, run_index }
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let layout = self.styled.layout().clone();
        let range = match (&self.host, prepaint.run_index, &state.0) {
            (Some(host), Some(run_index), _) => host.projected_range(run_index),
            (_, _, RichTextRequestInner::Standalone(standalone)) => standalone
                .handle
                .snapshot(cx)
                .and_then(|s| s.window_points())
                .and_then(|pts| project_run_range(&self.text, &layout, pts.anchor(), pts.cursor())),
            _ => None,
        };
        if let Some(range) = range {
            let color = self
                .selection
                .unwrap_or_else(|| gpui_kit::base::Theme::global(cx).tokens.colors.selection);
            let line = layout.line_height();
            for (left, top, right) in selection_fragments(&layout, range) {
                if right > left {
                    window.paint_quad(fill(
                        Bounds::from_corners(point(left, top), point(right, top + line)),
                        color,
                    ));
                }
            }
        }
        window.with_text_style(Some(self.style.clone()), |window| {
            self.styled.paint(
                global_id,
                inspector_id,
                bounds,
                &mut (),
                &mut (),
                window,
                cx,
            );
        });
        if prepaint.hitbox.is_hovered(window) {
            let over_link =
                !self.links.is_empty() && self.link_at(&layout, window.mouse_position()).is_some();
            window.set_cursor_style(
                if over_link {
                    crate::theme::navigation_cursor()
                } else {
                    CursorStyle::IBeam
                },
                &prepaint.hitbox,
            );
        }
        if !self.links.is_empty() {
            let links = self.links.clone();
            let hitbox = prepaint.hitbox.clone();
            let host = self.host.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble
                    || event.button != MouseButton::Left
                    || !hitbox.is_hovered(window)
                {
                    return;
                }
                let has_selection = match &host {
                    Some(host) => host.has_selection(cx),
                    None => TextSelection::has_selection(window, cx),
                };
                if has_selection {
                    return;
                }
                let Ok(index) = layout.index_for_position(event.position) else {
                    return;
                };
                if let Some((_, url)) = links.iter().find(|(range, _)| range.contains(&index)) {
                    cx.open_url(url);
                }
            });
        }
    }
}
