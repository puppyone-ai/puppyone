//! Inline replacements share the paragraph's shaping, wrapping and selection.
//! Hit-testing uses the shaped text; copy (including offscreen boundaries)
//! uses the original text and treats each replacement as one atomic span.
use gpui::{
    AnyElement, App, AvailableSpace, Pixels, SharedString, Size, TextLayout, Window, point, px,
};
use std::{ops::Range, rc::Rc};

pub struct InlineReplacement {
    /// Non-overlapping source bytes, supplied in reading order.
    pub range: Range<usize>,
    /// Visible fallback text, or a non-breaking space reservation for `element`.
    pub text: String,
    pub element: Option<AnyElement>,
    /// Offset from the middle of the text line to the middle of the element.
    pub center_offset: Pixels,
}

#[derive(Clone)]
pub(super) struct RunText {
    pub display: SharedString,
    original: Option<Rc<Original>>,
}

struct Original {
    text: SharedString,
    spans: Vec<(Range<usize>, Range<usize>)>,
}

impl std::ops::Deref for RunText {
    type Target = str;
    fn deref(&self) -> &str {
        &self.display
    }
}

impl From<SharedString> for RunText {
    fn from(display: SharedString) -> Self {
        Self {
            display,
            original: None,
        }
    }
}

impl RunText {
    pub fn replace(source: SharedString, objects: &mut [InlineReplacement]) -> Self {
        let mut display = String::with_capacity(source.len());
        let mut spans = Vec::with_capacity(objects.len());
        let mut cursor = 0;
        for object in objects {
            display.push_str(&source[cursor..object.range.start]);
            let start = display.len();
            display.push_str(&object.text);
            cursor = object.range.end;
            let visible = start..display.len();
            spans.push((object.range.clone(), visible.clone()));
            object.range = visible;
        }
        display.push_str(&source[cursor..]);
        Self {
            display: display.into(),
            original: Some(Rc::new(Original {
                text: source,
                spans,
            })),
        }
    }

    pub fn source(&self) -> &str {
        self.original.as_ref().map_or(&self.display, |o| &o.text)
    }

    fn translate(&self, ix: usize, to_source: bool, end: bool) -> usize {
        let Some(o) = &self.original else { return ix };
        let count = o
            .spans
            .partition_point(|(s, d)| (if to_source { d.start } else { s.start }) < ix);
        if count == 0 {
            return ix;
        }
        let (s, d) = &o.spans[count - 1];
        let (from, to) = if to_source { (d, s) } else { (s, d) };
        if ix >= from.end {
            to.end + (ix - from.end)
        } else if end {
            to.end
        } else {
            to.start
        }
    }

    pub fn source_offset(&self, ix: usize) -> usize {
        self.translate(ix, true, false)
    }

    pub fn source_end(&self, ix: usize) -> usize {
        self.translate(ix, true, true)
    }

    pub fn display_offset(&self, ix: usize) -> usize {
        self.translate(ix, false, false)
    }

    pub fn copy(&self, range: Range<usize>) -> &str {
        if range.is_empty() {
            return "";
        }
        &self.source()[self.source_offset(range.start)..self.source_end(range.end)]
    }
}

impl InlineReplacement {
    pub(super) fn prepaint(&mut self, layout: &TextLayout, window: &mut Window, cx: &mut App) {
        let Some(element) = &mut self.element else {
            return;
        };
        // At a soft wrap the preceding index belongs to the previous line;
        // the *end* of our non-breaking reservation is always on our line.
        let Some(end) = layout.position_for_index(self.range.end) else {
            self.element = None;
            return;
        };
        let measured = element.layout_as_root(
            Size::new(AvailableSpace::MinContent, AvailableSpace::MinContent),
            window,
            cx,
        );
        // Center inside the reserved advance. Aligning to its right edge
        // would shift a standalone formula by up to a full space.
        let start = layout
            .position_for_index(self.range.start)
            .filter(|start| start.y == end.y)
            .map_or(layout.bounds().left(), |start| start.x);
        let left = (start + (end.x - start - measured.width) / 2.).max(layout.bounds().left());
        let top = end.y
            + ((layout.line_height() - measured.height) / 2. + self.center_offset).max(px(0.));
        element.prepaint_at(point(left, top), window, cx);
    }
}
