//! Selectable rich inline text GPUI element (`RichText`), with optional
//! inline anchored reference chips (icon, live hover wash/border/underline,
//! pointing-hand cursor, native tooltip anchor, and custom click routing).
use super::geometry::{project_run_range, selection_fragments, span_fragments};
use super::objects::{InlineReplacement, RunText};
use super::selection::DocumentSelection;
use gpui::{prelude::*, *};
use gpui_kit::base::{
    TextSelection, TextSelectionHandle, TextSelectionRegistration, TextSelectionRun,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    hash::{Hash, Hasher},
    ops::Range,
    rc::Rc,
    sync::Arc,
};

const TEXT_LAYOUT_CACHE_CAP: usize = 1024;
/// Height of an inline chip or code pill, in ems of the text around it.
const PILL_HEIGHT_EM: f32 = 1.32;

struct TextLayoutCache {
    tick: u64,
    entries: HashMap<(ElementId, u64), (u64, TextLayout)>,
    hits: usize,
    misses: usize,
}

impl TextLayoutCache {
    fn new() -> Self {
        Self {
            tick: 0,
            entries: HashMap::new(),
            hits: 0,
            misses: 0,
        }
    }

    fn get(&mut self, key: &(ElementId, u64)) -> Option<TextLayout> {
        let entry = self.entries.get_mut(key)?;
        self.tick = self.tick.wrapping_add(1);
        entry.0 = self.tick;
        self.hits = self.hits.saturating_add(1);
        Some(entry.1.clone())
    }

    fn insert(&mut self, key: (ElementId, u64), layout: TextLayout) {
        self.misses = self.misses.saturating_add(1);
        if self.entries.len() >= TEXT_LAYOUT_CACHE_CAP && !self.entries.contains_key(&key) {
            let evict_count = (TEXT_LAYOUT_CACHE_CAP / 4).max(1);
            let mut by_age: Vec<(u64, (ElementId, u64))> = self
                .entries
                .iter()
                .map(|(k, (stamp, _))| (*stamp, k.clone()))
                .collect();
            by_age.sort_unstable_by_key(|(stamp, _)| *stamp);
            for (_, k) in by_age.into_iter().take(evict_count) {
                self.entries.remove(&k);
            }
        }
        self.tick = self.tick.wrapping_add(1);
        self.entries.insert(key, (self.tick, layout));
    }
}

thread_local! {
    static TEXT_LAYOUT_CACHE: RefCell<TextLayoutCache> = RefCell::new(TextLayoutCache::new());
}

/// Returns `(hits, misses)` for the thread-local `RichText` `TextLayout` cache.
pub fn text_layout_cache_stats() -> (usize, usize) {
    TEXT_LAYOUT_CACHE.with_borrow(|c| (c.hits, c.misses))
}

/// Resets the thread-local `RichText` `TextLayout` cache hit/miss counters.
pub fn reset_text_layout_cache_stats() {
    TEXT_LAYOUT_CACHE.with_borrow_mut(|c| {
        c.hits = 0;
        c.misses = 0;
    });
}

fn hash_runs(text: &str, runs: &[TextRun]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    runs.len().hash(&mut h);
    for run in runs {
        run.len.hash(&mut h);
        run.font.family.hash(&mut h);
        run.font.weight.0.to_bits().hash(&mut h);
        std::mem::discriminant(&run.font.style).hash(&mut h);
        run.color.h.to_bits().hash(&mut h);
        run.color.s.to_bits().hash(&mut h);
        run.color.l.to_bits().hash(&mut h);
        run.color.a.to_bits().hash(&mut h);
        run.background_color.is_some().hash(&mut h);
        if let Some(bg) = run.background_color {
            bg.h.to_bits().hash(&mut h);
            bg.s.to_bits().hash(&mut h);
            bg.l.to_bits().hash(&mut h);
            bg.a.to_bits().hash(&mut h);
        }
        run.underline.is_some().hash(&mut h);
        run.strikethrough.is_some().hash(&mut h);
    }
    h.finish()
}

fn hash_layout_key(
    text: &str,
    runs_fingerprint: u64,
    style: &TextStyleRefinement,
    width_px: f32,
    scale_factor: f32,
) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.len().hash(&mut h);
    runs_fingerprint.hash(&mut h);
    style.font_family.hash(&mut h);
    style.font_weight.map(|w| w.0.to_bits()).hash(&mut h);
    style
        .font_style
        .map(|s| std::mem::discriminant(&s))
        .hash(&mut h);
    if let Some(sz) = style.font_size {
        format!("{sz:?}").hash(&mut h);
    }
    if let Some(lh) = style.line_height {
        format!("{lh:?}").hash(&mut h);
    }
    if let Some(c) = style.color {
        c.h.to_bits().hash(&mut h);
        c.s.to_bits().hash(&mut h);
        c.l.to_bits().hash(&mut h);
        c.a.to_bits().hash(&mut h);
    }
    style
        .white_space
        .map(|ws| std::mem::discriminant(&ws))
        .hash(&mut h);
    style
        .text_align
        .map(|ta| std::mem::discriminant(&ta))
        .hash(&mut h);
    width_px.round().to_bits().hash(&mut h);
    scale_factor.to_bits().hash(&mut h);
    h.finish()
}

/// Callback invoked when a user clicks a link range inside [`RichText`].
pub type LinkClickHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// Inline rounded pill chip anchored to a text byte range in [`RichText`].
pub struct RichTextChip {
    pub range: Range<usize>,
    pub bg: Rgba,
    pub hover_bg: Rgba,
    pub border: Rgba,
    pub hover_border: Rgba,
    pub hover_underline: Rgba,
    /// Horizontal width (px) reserved at the start of the chip for `icon`, so
    /// hover underline aligns strictly under the label text.
    pub icon_slot_width: f32,
    /// Leading semantic icon element painted inside the chip's left slot.
    pub icon: Option<AnyElement>,
    /// Optional transparent tooltip overlay (`div().id(...).size_full().tooltip(...)`)
    /// anchored to the chip's pill bounds.
    pub tooltip_anchor: Option<AnyElement>,
}

/// Non-interactive rounded inline background pill (e.g. inline code spans)
/// painted beneath text without hover underline or pointer cursor.
pub struct RichTextPill {
    pub range: Range<usize>,
    pub bg: Rgba,
    pub radius: f32,
}

pub struct RichText {
    id: ElementId,
    order: u64,
    row_index: usize,
    host: Option<DocumentSelection>,
    join_before: &'static str,
    text: RunText,
    objects: Vec<InlineReplacement>,
    runs: Arc<Vec<TextRun>>,
    runs_fingerprint: Option<u64>,
    cache_width: Option<f32>,
    skip_layout_cache: bool,
    styled: Option<StyledText>,
    style: TextStyleRefinement,
    links: Vec<(Range<usize>, SharedString)>,
    chips: Vec<RichTextChip>,
    pills: Vec<RichTextPill>,
    on_link_click: Option<LinkClickHandler>,
    selection: Option<Hsla>,
}

struct StandaloneRichTextState {
    handle: TextSelectionHandle,
    layout: Rc<RefCell<Option<(RunText, TextLayout)>>>,
    _refresh: Subscription,
}

struct RichTextElementState {
    standalone: Option<Rc<StandaloneRichTextState>>,
    hovered_chip: Rc<Cell<Option<usize>>>,
}

pub struct RichTextRequestState {
    standalone: Option<Rc<StandaloneRichTextState>>,
    hovered_chip: Rc<Cell<Option<usize>>>,
}

pub struct RichTextPrepaintState {
    hitbox: Hitbox,
    run_key: Option<(usize, usize)>,
    chip_pills: Vec<Vec<Bounds<Pixels>>>,
    inline_pills: Vec<Vec<Bounds<Pixels>>>,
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
            runs: Arc::new(runs),
            runs_fingerprint: None,
            cache_width: None,
            skip_layout_cache: false,
            styled: None,
            text: text.into(),
            objects: vec![],
            style,
            links: vec![],
            chips: vec![],
            pills: vec![],
            on_link_click: None,
            selection: None,
        }
    }

    /// Creates a [`RichText`] backed by shared, pre-fingerprinted [`TextRun`]s so
    /// scroll frames hitting the `TextLayout` cache perform zero `Vec<TextRun>`
    /// cloning and zero run validation.
    pub fn with_shared_runs(
        id: impl Into<ElementId>,
        text: SharedString,
        runs: Arc<Vec<TextRun>>,
        runs_fingerprint: u64,
        style: TextStyleRefinement,
    ) -> Self {
        Self {
            id: id.into(),
            order: 0,
            row_index: 0,
            host: None,
            join_before: "\n",
            runs,
            runs_fingerprint: Some(runs_fingerprint),
            cache_width: None,
            skip_layout_cache: false,
            styled: None,
            text: text.into(),
            objects: vec![],
            style,
            links: vec![],
            chips: vec![],
            pills: vec![],
            on_link_click: None,
            selection: None,
        }
    }

    /// Supplies the enclosing content column width (px) so `TextLayout` cache
    /// keys invalidate immediately on window resize or sidebar toggle.
    pub fn cache_width(mut self, width: f32) -> Self {
        self.cache_width = Some(width);
        self
    }

    /// Bypasses the global `TEXT_LAYOUT_CACHE` for transient frames (such as
    /// active streaming/fading tail blocks) so 60Hz intermediate states never
    /// evict settled historical paragraphs from the shared layout cache.
    pub fn skip_layout_cache(mut self, skip: bool) -> Self {
        self.skip_layout_cache = skip;
        self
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

    pub fn chips(mut self, chips: Vec<RichTextChip>) -> Self {
        self.chips = chips;
        self
    }

    pub fn pills(mut self, pills: Vec<RichTextPill>) -> Self {
        self.pills = pills;
        self
    }

    /// Replace source ranges after attaching runs and decorations. An image can
    /// arrive after the text, so the original layout fingerprint no longer applies.
    pub fn inline_replacements(mut self, mut objects: Vec<InlineReplacement>) -> Self {
        if objects.is_empty() {
            return self;
        }
        let text = RunText::replace(self.text.display, &mut objects);
        let mut offset = 0;
        let runs = Arc::make_mut(&mut self.runs);
        runs.retain_mut(|run| {
            let start = text.display_offset(offset);
            offset += run.len;
            run.len = text.display_offset(offset) - start;
            run.len > 0
        });
        for range in self
            .links
            .iter_mut()
            .map(|(range, _)| range)
            .chain(self.chips.iter_mut().map(|chip| &mut chip.range))
            .chain(self.pills.iter_mut().map(|pill| &mut pill.range))
        {
            *range = text.display_offset(range.start)..text.display_offset(range.end);
        }
        self.text = text;
        self.objects = objects;
        self.runs_fingerprint = None;
        self
    }

    pub fn on_link_click(mut self, handler: LinkClickHandler) -> Self {
        self.on_link_click = Some(handler);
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

fn chip_at_position(pills: &[Vec<Bounds<Pixels>>], position: Point<Pixels>) -> Option<usize> {
    pills
        .iter()
        .position(|rects| rects.iter().any(|rect| rect.contains(&position)))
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
        let text = self.text.display.clone();
        let hosted = self.host.is_some();
        let req_state = window.with_element_state(
            global_id.expect("RichText has a stable id"),
            |retained: Option<RichTextElementState>, window| {
                let state = retained.unwrap_or_else(|| {
                    let standalone = (!hosted).then(|| {
                        let handle = TextSelectionHandle::new(text.to_string(), cx);
                        let layout_slot: Rc<RefCell<Option<(RunText, TextLayout)>>> =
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
                                    .map(|r| super::strip_inline_spacers(text.copy(r)))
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
                    RichTextElementState {
                        standalone,
                        hovered_chip: Rc::new(Cell::new(None)),
                    }
                });
                let out = RichTextRequestState {
                    standalone: state.standalone.clone(),
                    hovered_chip: state.hovered_chip.clone(),
                };
                (out, state)
            },
        );
        let mut styled = if self.skip_layout_cache {
            StyledText::new(self.text.display.clone()).with_runs((*self.runs).clone())
        } else {
            let width_px = self
                .cache_width
                .unwrap_or_else(|| f32::from(window.viewport_size().width));
            let runs_fp = self
                .runs_fingerprint
                .unwrap_or_else(|| hash_runs(self.text.as_ref(), &self.runs));
            let key_hash = hash_layout_key(
                self.text.as_ref(),
                runs_fp,
                &self.style,
                width_px,
                window.scale_factor(),
            );
            let cache_key = (self.id.clone(), key_hash);
            let cached = TEXT_LAYOUT_CACHE.with_borrow_mut(|cache| cache.get(&cache_key));
            if let Some(layout) = cached {
                // A cache hit matches the column hint, not necessarily the
                // final width GPUI will measure inside the row.
                StyledText::new(self.text.display.clone())
                    .with_cached_layout(layout, self.runs.clone())
            } else {
                let styled =
                    StyledText::new(self.text.display.clone()).with_runs((*self.runs).clone());
                TEXT_LAYOUT_CACHE.with_borrow_mut(|cache| {
                    cache.insert(cache_key, styled.layout().clone());
                });
                styled
            }
        };
        let (layout_id, ()) = window.with_text_style(Some(self.style.clone()), |window| {
            styled.request_layout(global_id, inspector_id, window, cx)
        });
        self.styled = Some(styled);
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
        let styled = self.styled.as_mut().expect("RichText styled layout");
        window.with_text_style(Some(self.style.clone()), |window| {
            styled.prepaint(global_id, inspector_id, bounds, &mut (), window, cx);
        });
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let layout = styled.layout().clone();
        let mask = window.content_mask().bounds;
        let visible = bounds.intersect(&mask);
        let run_key = match (&self.host, &state.standalone) {
            (Some(host), _) => {
                // Keep horizontal clipping (e.g. code blocks / tables) while preserving full
                // vertical bounds so overscan / partially clipped rows stay selectable when
                // scrolled into view by `gpui-fast` layer compositing.
                let left = bounds.left().max(mask.left());
                let right = bounds.right().min(mask.right());
                let raw_bounds = if right > left && bounds.size.height > px(0.) {
                    Bounds::from_corners(point(left, bounds.top()), point(right, bounds.bottom()))
                } else {
                    Bounds::default()
                };
                Some(host.push_run(
                    self.row_index,
                    self.text.clone(),
                    layout.clone(),
                    raw_bounds,
                    self.join_before,
                ))
            }
            (None, Some(standalone)) => {
                *standalone.layout.borrow_mut() = Some((self.text.clone(), layout.clone()));
                standalone.handle.set_hit_test_runs(
                    &[
                        TextSelectionRun::new(self.text.display.clone(), layout.clone(), visible)
                            .with_document_order(self.order),
                    ],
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

        let line = layout.line_height();
        // Chips and code pills hug the glyphs (~1.3em tall), centred on the
        // line, so a pill never fills the line box and crowds the lines
        // above and below it.
        let font_size = window.with_text_style(Some(self.style.clone()), |window| {
            window.text_style().font_size.to_pixels(window.rem_size())
        });
        let inset_y = ((line - font_size * PILL_HEIGHT_EM) / 2.).max(px(1.5));
        let mut chip_pills = Vec::with_capacity(self.chips.len());
        for chip in &mut self.chips {
            let rects: Vec<Bounds<Pixels>> =
                span_fragments(&self.text, &layout, chip.range.clone())
                    .into_iter()
                    .filter(|(left, _, right)| *right > *left)
                    .map(|(left, top, right)| {
                        Bounds::from_corners(
                            point(left - px(3.), top + inset_y),
                            point(right + px(3.), top + line - inset_y),
                        )
                    })
                    .collect();
            if let Some(first) = rects.first().copied() {
                if let Some(icon) = chip.icon.as_mut() {
                    let measured = icon.layout_as_root(
                        Size::new(AvailableSpace::MinContent, AvailableSpace::MinContent),
                        window,
                        cx,
                    );
                    let origin = point(
                        first.origin.x + px(6.),
                        first.origin.y + ((first.size.height - measured.height) / 2.).max(px(0.)),
                    );
                    icon.prepaint_at(origin, window, cx);
                }
                if let Some(anchor) = chip.tooltip_anchor.as_mut() {
                    anchor.layout_as_root(Size::<AvailableSpace>::from(first.size), window, cx);
                    anchor.prepaint_at(first.origin, window, cx);
                }
            }
            chip_pills.push(rects);
        }

        for object in &mut self.objects {
            object.prepaint(&layout, window, cx);
        }
        let mut inline_pills = Vec::with_capacity(self.pills.len());
        for pill in &self.pills {
            let rects: Vec<Bounds<Pixels>> =
                span_fragments(&self.text, &layout, pill.range.clone())
                    .into_iter()
                    .filter(|(left, _, right)| *right > *left)
                    .map(|(left, top, right)| {
                        Bounds::from_corners(
                            point(left - px(2.), top + inset_y),
                            point(right + px(2.), top + line - inset_y),
                        )
                    })
                    .collect();
            inline_pills.push(rects);
        }

        RichTextPrepaintState {
            hitbox,
            run_key,
            chip_pills,
            inline_pills,
        }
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
        let layout = self
            .styled
            .as_ref()
            .expect("RichText styled layout")
            .layout()
            .clone();
        let hovered_chip_idx = if prepaint.hitbox.is_hovered(window) && !self.chips.is_empty() {
            chip_at_position(&prepaint.chip_pills, window.mouse_position())
        } else {
            None
        };
        state.hovered_chip.set(hovered_chip_idx);

        // Paint non-interactive rounded inline code pills cleanly beneath text.
        for (pill, rects) in self.pills.iter().zip(prepaint.inline_pills.iter()) {
            if pill.bg.a <= 0. {
                continue;
            }
            for rect in rects {
                window.paint_quad(PaintQuad {
                    bounds: *rect,
                    corner_radii: Corners::all(px(pill.radius)),
                    background: pill.bg.into(),
                    border_widths: Edges::default(),
                    border_color: Rgba::default().into(),
                    border_style: BorderStyle::Solid,
                });
            }
        }

        // Paint inline chip pills (fill, subtle border, and crisp hover underline).
        for (idx, (chip, rects)) in self
            .chips
            .iter()
            .zip(prepaint.chip_pills.iter())
            .enumerate()
        {
            let hovered = hovered_chip_idx == Some(idx);
            let bg = if hovered { chip.hover_bg } else { chip.bg };
            let border = if hovered {
                chip.hover_border
            } else {
                chip.border
            };
            let has_border = border.a > 0.;
            for (frag_idx, rect) in rects.iter().enumerate() {
                if bg.a > 0. || has_border {
                    window.paint_quad(PaintQuad {
                        bounds: *rect,
                        corner_radii: Corners::all(px(6.)),
                        background: bg.into(),
                        border_widths: if has_border {
                            Edges::all(px(1.))
                        } else {
                            Edges::default()
                        },
                        border_color: border.into(),
                        border_style: BorderStyle::Solid,
                    });
                }
                if hovered && chip.hover_underline.a > 0. {
                    let left_inset = if frag_idx == 0 && chip.icon_slot_width > 0. {
                        px(chip.icon_slot_width + 6.)
                    } else {
                        px(5.)
                    };
                    let u_left = (rect.origin.x + left_inset).min(rect.right() - px(5.));
                    let u_right = (rect.right() - px(5.)).max(u_left);
                    if u_right > u_left {
                        window.paint_quad(fill(
                            Bounds::from_corners(
                                point(u_left, rect.bottom() - px(3.)),
                                point(u_right, rect.bottom() - px(2.)),
                            ),
                            chip.hover_underline,
                        ));
                    }
                }
            }
        }

        for object in &mut self.objects {
            if let Some(element) = &mut object.element {
                element.paint(window, cx);
            }
        }
        let range = match (&self.host, prepaint.run_key, &state.standalone) {
            (Some(host), Some(run_key), _) => host.projected_range(run_key),
            (None, _, Some(standalone)) => standalone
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
            self.styled.as_mut().expect("RichText styled layout").paint(
                global_id,
                inspector_id,
                bounds,
                &mut (),
                &mut (),
                window,
                cx,
            );
        });

        // Paint leading icons and native tooltip anchors for inline chips.
        for chip in &mut self.chips {
            if let Some(icon) = chip.icon.as_mut() {
                icon.paint(window, cx);
            }
            if let Some(anchor) = chip.tooltip_anchor.as_mut() {
                anchor.paint(window, cx);
            }
        }

        if prepaint.hitbox.is_hovered(window) {
            let over_link = hovered_chip_idx.is_some()
                || (!self.links.is_empty()
                    && self.link_at(&layout, window.mouse_position()).is_some());
            window.set_cursor_style(
                if over_link {
                    // Inline file/web entity links always show a pointing hand
                    // so users get unmistakable click affordance.
                    CursorStyle::PointingHand
                } else {
                    CursorStyle::IBeam
                },
                &prepaint.hitbox,
            );
        }

        // Track hover transitions across inline chips and refresh ONLY when the
        // hovered chip index actually changes (zero wasted repaints).
        if !self.chips.is_empty() {
            let hitbox = prepaint.hitbox.clone();
            let pills = prepaint.chip_pills.clone();
            let hovered_slot = state.hovered_chip.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, _| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let next = if hitbox.is_hovered(window) {
                    chip_at_position(&pills, event.position)
                } else {
                    None
                };
                if hovered_slot.get() != next {
                    hovered_slot.set(next);
                    window.refresh();
                }
            });
        }

        if !self.links.is_empty() {
            let links = self.links.clone();
            let hitbox = prepaint.hitbox.clone();
            let host = self.host.clone();
            let on_link_click = self.on_link_click.clone();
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
                    if let Some(handler) = &on_link_click {
                        handler(url, window, cx);
                    } else {
                        cx.open_url(url);
                    }
                }
            });
        }
    }
}
