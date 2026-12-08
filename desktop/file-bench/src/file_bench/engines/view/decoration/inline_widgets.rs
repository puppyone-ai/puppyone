//! Inline visual decorations (`Underline`, `InlineImage`, `Superscript`, `InlineWidget`).
use gpui::{Rgba, SharedString};
use std::{ops::Range, rc::Rc};

/// `gap` apart, `text-underline-offset: 2px` under the baseline of text
/// `size` tall.
#[derive(Clone, Debug, PartialEq)]
pub struct Underline {
    pub range: Range<usize>,
    pub color: Rgba,
    pub dash: f32,
    pub gap: f32,
    pub size: f32,
}

/// The image for a line: its background (a formula is drawn on it), the
/// line's width and font size. `None` while it is not ready.
pub type DrawInline = Rc<
    dyn Fn(
        Option<Rgba>,
        f32,
        f32,
        &mut gpui::Window,
        &mut gpui::App,
    ) -> Option<crate::render_service::Rendered>,
>;

/// An element drawn over an inline image's room instead of its image (an
/// audio player in a sentence): the owning view, the room's width and
/// height.
pub type DrawElement = Rc<
    dyn Fn(
        &gpui::WeakEntity<super::super::editor::EditorView>,
        f32,
        f32,
        &mut gpui::Window,
        &mut gpui::App,
    ) -> gpui::AnyElement,
>;

/// A replaced range drawn as an image in the text flow once it is ready
/// (an inline formula, a picture beside text).
#[derive(Clone)]
pub struct InlineImage {
    pub range: Range<usize>,
    /// Inline padding on each side, in ems of the line's font.
    pub pad: f32,
    /// Corner radius of the drawn image.
    pub radius: f32,
    pub draw: DrawInline,
    /// Drawn in the image's room instead of the image, when set; `draw`
    /// still gives the room's size and baseline.
    pub element: Option<DrawElement>,
}

/// Text set as `<sup>` or `<sub>`: at its own size and colour, its baseline
/// shifted (`vertical-align: super` / `sub`). One shaped run has one size,
/// so the leaf keeps the text's room, transparent, and the renderer paints
/// it.
#[derive(Clone, Debug, PartialEq)]
pub struct Superscript {
    pub range: Range<usize>,
    pub text: SharedString,
    /// `None`: `font-size: smaller` (the line's size ÷ 1.2).
    pub size: Option<f32>,
    /// `None`: the line's colour.
    pub color: Option<Rgba>,
    /// `vertical-align: sub` rather than `super`.
    pub lower: bool,
}

/// Payload of a first-class [`InlineWidget`] (`TA-12`).
#[derive(Clone)]
pub enum InlineWidgetKind {
    /// Source shown as replacement text (an HTML entity, an emoji shortcode).
    Text(SharedString),
    /// Shifted `<sup>` / `<sub>` run (`room_text` reserves space in the shaped
    /// leaf while `sup` paints shifted on top).
    Superscript {
        room_text: SharedString,
        sup: Superscript,
    },
    /// Inline rendered image (e.g. inline KaTeX formula or inline picture),
    /// showing `fallback` until `image.draw` returns `Some`.
    Image {
        fallback: SharedString,
        image: InlineImage,
    },
}

/// Unified first-class inline widget decoration (`TA-12`), sorted by
/// `(range.start, range.end)` and mappable across [`ChangeSet`].
#[derive(Clone)]
pub struct InlineWidget {
    pub range: Range<usize>,
    pub kind: InlineWidgetKind,
}

impl InlineWidget {
    pub fn text(range: Range<usize>, text: impl Into<SharedString>) -> Self {
        Self {
            range,
            kind: InlineWidgetKind::Text(text.into()),
        }
    }

    pub fn superscript(
        range: Range<usize>,
        room_text: impl Into<SharedString>,
        sup: Superscript,
    ) -> Self {
        Self {
            range,
            kind: InlineWidgetKind::Superscript {
                room_text: room_text.into(),
                sup,
            },
        }
    }

    pub fn image(
        range: Range<usize>,
        fallback: impl Into<SharedString>,
        image: InlineImage,
    ) -> Self {
        Self {
            range,
            kind: InlineWidgetKind::Image {
                fallback: fallback.into(),
                image,
            },
        }
    }

    /// Text placed into the shaped `LeafText` for this inline widget before any
    /// ready image room overrides it.
    pub fn display_text(&self) -> &SharedString {
        match &self.kind {
            InlineWidgetKind::Text(text) => text,
            InlineWidgetKind::Superscript { room_text, .. } => room_text,
            InlineWidgetKind::Image { fallback, .. } => fallback,
        }
    }

    pub fn as_text(&self) -> Option<&SharedString> {
        match &self.kind {
            InlineWidgetKind::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn replaces_text(&self) -> bool {
        match &self.kind {
            InlineWidgetKind::Text(_) | InlineWidgetKind::Image { .. } => true,
            InlineWidgetKind::Superscript { sup, .. } => sup.size.is_some(),
        }
    }

    pub fn as_superscript(&self) -> Option<&Superscript> {
        match &self.kind {
            InlineWidgetKind::Superscript { sup, .. } => Some(sup),
            _ => None,
        }
    }

    pub fn as_image(&self) -> Option<(&SharedString, &InlineImage)> {
        match &self.kind {
            InlineWidgetKind::Image { fallback, image } => Some((fallback, image)),
            _ => None,
        }
    }
}
