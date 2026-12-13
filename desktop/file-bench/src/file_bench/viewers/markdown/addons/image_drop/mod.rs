//! File drop preview add-on (product `features/image/markdownImageDropPreview.ts`,
//! `markdownImageDropGeometry.ts`, `markdown-image-drop.css`; `R8`
//! `ADDON_CORE_PORTS`): while an image file is dragged over the document,
//! a 2px accent line marks the block boundary a release inserts it at
//! ([`Insert::Block`]); while any other workspace file is, a 2px accent
//! caret marks the place in the text its link goes ([`Insert::Inline`],
//! Obsidian's file drop). The view scrolls when the pointer rests near its
//! top or bottom edge. The mark lives in the view's overlay: never in the
//! text, history or persistence. Imports only the
//! `core::syntax::insert_boundaries` and `core::interaction::link_drop`
//! ports.
use crate::file_bench::{
    engines::text::{
        buffer::Buffer,
        change::{Change, ChangeSet},
        selection::Selection,
        state::{Applied, EditorState, Transaction, UserEvent},
    },
    engines::view::{EditorView, extension::plugins::ViewPlugin, layout::DocLayout},
    viewers::markdown::core::{
        interaction::link_drop::LinkDropPorts,
        syntax::insert_boundaries::{InsertBoundaries, InsertBoundaryProvider},
    },
};
use gpui::{prelude::*, *};
use std::{any::Any, rc::Rc, time::Instant};

/// What the dragged file becomes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Insert {
    /// An image: its own paragraph at a block boundary.
    #[default]
    Block,
    /// A link to the file, in the text under the pointer.
    Inline,
}

/// Where a release inserts, and the mark showing it: the boundary's line or
/// the caret (window coordinates of the frame it was resolved in).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DropAnchor {
    pub position: usize,
    pub mark: Bounds<Pixels>,
}

pub struct ImageDropAddon {
    provider: InsertBoundaryProvider,
    links: LinkDropPorts,
    cached: Option<Rc<InsertBoundaries>>,
    /// The pointer of the drag in progress, in window coordinates, and what
    /// it carries.
    point: Option<(Point<Pixels>, Insert)>,
    /// What the last preview painted, for the revision it read.
    painted: Option<(u64, Option<DropAnchor>)>,
    scrolling: Option<Task<()>>,
}

/// `imageDropScrollVelocity`: px/s, negative upward. Smaller views have
/// smaller edge zones (at most 48px), leaving a still centre.
pub fn scroll_velocity(y: f32, top: f32, bottom: f32) -> f32 {
    let zone = 48_f32.min((bottom - top) / 3.);
    if zone <= 0. || y < top || y > bottom {
        return 0.;
    }
    let depth = if y < top + zone {
        (y - top - zone) / zone
    } else {
        ((y - bottom + zone) / zone).max(0.)
    };
    depth * 480.
}

/// Top of the row (or widget block) holding `offset`, in layout coordinates.
fn top_of(layout: &DocLayout, offset: usize) -> Option<Pixels> {
    if layout.leaf_of(offset).is_some() {
        return Some(layout.caret(offset, false).row_top);
    }
    layout
        .blocks
        .iter()
        .find(|b| b.source.start <= offset && offset <= b.source.end)
        .map(|b| b.bounds.top())
}

fn bottom_of(layout: &DocLayout, offset: usize) -> Option<Pixels> {
    if layout.leaf_of(offset).is_some() {
        let caret = layout.caret(offset, true);
        return Some(caret.row_top + caret.row_height);
    }
    layout
        .blocks
        .iter()
        .find(|b| b.source.start <= offset && offset <= b.source.end)
        .map(|b| b.bounds.bottom())
}

/// `resolveMarkdownImageDrop`: the boundary nearest `point` between the
/// insertion blocks (each split at its vertical middle), read from the
/// laid-out geometry only. `None` outside the viewport, at a refused
/// boundary, or when the boundary itself is out of view.
fn resolve(
    view: &EditorView,
    boundaries: &InsertBoundaries,
    point: Point<Pixels>,
) -> Option<DropAnchor> {
    let state = view.state();
    let layout = view.layout().filter(|l| l.revision == state.revision)?;
    let viewport = layout.bounds;
    if point.x < viewport.left()
        || point.x > viewport.right()
        || point.y < viewport.top()
        || point.y > viewport.bottom()
    {
        return None;
    }
    // The frame was laid out at `layout.scroll`; the view may have scrolled.
    let shift = px(view.scroll_top()) - layout.scroll;
    let y = point.y + shift;
    let (first, last) = (
        layout.blocks.first()?.source.start,
        layout.blocks.last()?.source.end,
    );
    let blocks = &boundaries.blocks;
    let (mut low, mut high) = (0, blocks.len());
    while low < high {
        let mid = low + (high - low) / 2;
        let block = &blocks[mid];
        let above = if block.to < first {
            true
        } else if block.from > last {
            false
        } else {
            match (top_of(layout, block.from), bottom_of(layout, block.to)) {
                (Some(top), Some(bottom)) => y >= (top + bottom) / 2.,
                (None, _) => true,
                (Some(_), None) => false,
            }
        };
        if above {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    if low == blocks.len() && !boundaries.end_allowed {
        return None;
    }
    if low > 0 && !blocks[low - 1].after_allowed {
        return None;
    }
    let above = low
        .checked_sub(1)
        .and_then(|i| bottom_of(layout, blocks[i].to));
    let below = blocks.get(low).and_then(|b| top_of(layout, b.from));
    let boundary = match (above, below) {
        (Some(a), Some(b)) => (a + b) / 2.,
        (Some(edge), None) | (None, Some(edge)) => edge,
        (None, None) if blocks.is_empty() => {
            let end = state.doc.len();
            if layout.leaf_of(end).is_some() {
                let caret = layout.caret(end, false);
                if boundaries.body_from > 0 {
                    caret.row_top + caret.row_height
                } else {
                    caret.row_top
                }
            } else {
                layout.blocks.first()?.bounds.top()
            }
        }
        (None, None) => return None,
    };
    let y = boundary - shift;
    // A long paragraph can put both boundaries out of view: no pretend line
    // at the viewport edge.
    if y < viewport.top() || y > viewport.bottom() {
        return None;
    }
    let position = match low {
        0 => blocks.first().map_or(state.doc.len(), |b| b.from),
        _ => blocks[low - 1].to,
    };
    boundaries.indent_at(state.doc.len(), position)?;
    let rail = layout.blocks.first()?.bounds;
    let left = rail.left().max(viewport.left());
    let right = rail.right().min(viewport.right());
    Some(DropAnchor {
        position,
        mark: Bounds::new(
            gpui::point(left, y - px(1.)),
            size((right - left).max(px(0.)), px(2.)),
        ),
    })
}

/// Where a link released at `pointer` goes: the text offset under it, as
/// the link port moves it, with the caret there. `None` outside the
/// viewport, where the port refuses, off the text (a widget block) or when
/// the caret is out of view.
fn resolve_inline(
    view: &EditorView,
    links: &LinkDropPorts,
    pointer: Point<Pixels>,
) -> Option<DropAnchor> {
    let state = view.state();
    let layout = view.layout().filter(|l| l.revision == state.revision)?;
    let viewport = layout.bounds;
    if !viewport.contains(&pointer) {
        return None;
    }
    let shift = px(view.scroll_top()) - layout.scroll;
    let (offset, upstream) = layout.offset_at(point(pointer.x, pointer.y + shift));
    let position = (links.position)(&state.doc, state.revision, offset)?;
    layout.leaf_of(position)?;
    let caret = layout.caret(position, upstream && position == offset);
    let top = caret.top - shift;
    if top + caret.height < viewport.top() || top > viewport.bottom() {
        return None;
    }
    Some(DropAnchor {
        position,
        mark: Bounds::new(point(caret.x - px(1.), top), size(px(2.), caret.height)),
    })
}

impl ImageDropAddon {
    pub fn install(provider: InsertBoundaryProvider, links: LinkDropPorts) -> Box<dyn ViewPlugin> {
        Box::new(Self {
            provider,
            links,
            cached: None,
            point: None,
            painted: None,
            scrolling: None,
        })
    }

    fn boundaries(&mut self, doc: &Buffer, revision: u64) -> Rc<InsertBoundaries> {
        match &self.cached {
            Some(cached) if cached.revision == revision => cached.clone(),
            _ => {
                let fresh = Rc::new((self.provider)(doc, revision));
                self.cached = Some(fresh.clone());
                fresh
            }
        }
    }

    fn boundaries_of(view: &mut EditorView) -> Option<Rc<InsertBoundaries>> {
        let (doc, revision) = (view.state().doc.clone(), view.state().revision);
        Some(view.plugin_mut::<Self>()?.boundaries(&doc, revision))
    }

    /// Where a release at `point` would insert `insert`, if anywhere.
    fn resolve_at(
        view: &mut EditorView,
        point: Point<Pixels>,
        insert: Insert,
    ) -> Option<DropAnchor> {
        match insert {
            Insert::Block => {
                let boundaries = Self::boundaries_of(view)?;
                resolve(view, &boundaries, point)
            }
            Insert::Inline => {
                let links = view.plugin::<Self>()?.links.clone();
                resolve_inline(view, &links, point)
            }
        }
    }

    /// Paints where a release at `point` would insert `insert`; `false`
    /// where it cannot go (the drop is refused there).
    pub fn preview(
        view: &mut EditorView,
        point: Point<Pixels>,
        insert: Insert,
        cx: &mut Context<EditorView>,
    ) -> bool {
        if view.read_only() || view.plugin::<Self>().is_none() {
            Self::clear(view, cx);
            return false;
        }
        let anchor = Self::resolve_at(view, point, insert);
        let revision = view.state().revision;
        let bounds = view.layout().map(|l| l.bounds);
        let Some(addon) = view.plugin_mut::<Self>() else {
            return false;
        };
        addon.point = Some((point, insert));
        if addon.painted != Some((revision, anchor)) {
            addon.painted = Some((revision, anchor));
            cx.notify();
        }
        let moving = bounds.is_some_and(|b| {
            scroll_velocity(
                f32::from(point.y),
                f32::from(b.top()),
                f32::from(b.bottom()),
            ) != 0.
        });
        if moving && addon.scrolling.is_none() {
            addon.scrolling = Some(cx.spawn(async move |this, cx| {
                let mut last = Instant::now();
                let mut carry = 0_f32;
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(16))
                        .await;
                    let going = this
                        .update(cx, |view, cx| {
                            Self::scroll_step(view, &mut last, &mut carry, cx)
                        })
                        .unwrap_or(false);
                    if !going {
                        break;
                    }
                }
            }));
        }
        anchor.is_some()
    }

    /// One frame of edge scrolling; `false` ends it.
    fn scroll_step(
        view: &mut EditorView,
        last: &mut Instant,
        carry: &mut f32,
        cx: &mut Context<EditorView>,
    ) -> bool {
        let Some(((point, insert), bounds, max)) = view
            .plugin::<Self>()
            .and_then(|addon| addon.point)
            .zip(view.layout().map(|l| (l.bounds, l.max_scroll())))
            .map(|(point, (bounds, max))| (point, bounds, max))
        else {
            return Self::stop_scrolling(view);
        };
        let velocity = scroll_velocity(
            f32::from(point.y),
            f32::from(bounds.top()),
            f32::from(bounds.bottom()),
        );
        let now = Instant::now();
        let elapsed = now.duration_since(*last).as_secs_f32().min(0.034);
        *last = now;
        *carry += velocity * elapsed;
        let whole = carry.trunc();
        *carry -= whole;
        if velocity == 0. {
            return Self::stop_scrolling(view);
        }
        if whole != 0. {
            let before = view.scroll_top();
            let next = (before + whole).clamp(0., max.max(before));
            if next == before {
                return Self::stop_scrolling(view);
            }
            view.set_scroll_top(next, cx);
            Self::preview(view, point, insert, cx);
        }
        true
    }

    fn stop_scrolling(view: &mut EditorView) -> bool {
        if let Some(addon) = view.plugin_mut::<Self>() {
            // The running task ends on its own; dropping it here would
            // cancel the frame that is reporting.
            if let Some(task) = addon.scrolling.take() {
                task.detach();
            }
        }
        false
    }

    /// Takes the preview away (the drag left, ended or was cancelled).
    pub fn clear(view: &mut EditorView, cx: &mut Context<EditorView>) {
        if let Some(addon) = view.plugin_mut::<Self>() {
            addon.point = None;
            addon.scrolling = None;
            if addon.painted.take().is_some() {
                cx.notify();
            }
        }
    }

    /// Where a release at `point` inserts `insert`: once a hover was
    /// painted, there (a later relayout must not pick another place).
    pub fn capture(
        view: &mut EditorView,
        point: Point<Pixels>,
        insert: Insert,
        cx: &mut Context<EditorView>,
    ) -> Option<usize> {
        let revision = view.state().revision;
        let addon = view.plugin::<Self>()?;
        let anchor = match (addon.point, addon.painted) {
            (None, _) => (!view.read_only())
                .then(|| Self::resolve_at(view, point, insert))
                .flatten(),
            (Some((_, shown)), Some((painted, anchor)))
                if painted == revision && shown == insert =>
            {
                anchor
            }
            _ => None,
        };
        Self::clear(view, cx);
        anchor.map(|a| a.position)
    }

    /// `insertMarkdownImageAt`: `snippet` at `position` as one source
    /// transaction and one undo step, the caret after it.
    pub fn insert(
        view: &mut EditorView,
        position: usize,
        snippet: &str,
        cx: &mut Context<EditorView>,
    ) -> bool {
        if view.read_only() {
            return false;
        }
        let Some(boundaries) = Self::boundaries_of(view) else {
            return false;
        };
        let Some((insert, caret)) = boundaries.image_insert(&view.state().doc, position, snippet)
        else {
            return false;
        };
        let changes = ChangeSet::new(vec![Change {
            range: position..position,
            insert,
        }]);
        view.dispatch(
            Transaction::edit(changes, Some(Selection::cursor(caret)), UserEvent::Paste),
            cx,
        );
        true
    }
}

impl ImageDropAddon {
    /// A link to the workspace file `path` from the document `document`
    /// (both workspace-relative) at `position`, where the link port still
    /// puts one: one source transaction and one undo step, the caret after
    /// it.
    pub fn insert_link(
        view: &mut EditorView,
        position: usize,
        document: &str,
        path: &str,
        cx: &mut Context<EditorView>,
    ) -> bool {
        if view.read_only() {
            return false;
        }
        let Some(links) = view.plugin::<Self>().map(|addon| addon.links.clone()) else {
            return false;
        };
        let state = view.state();
        if position > state.doc.len()
            || (links.position)(&state.doc, state.revision, position) != Some(position)
        {
            return false;
        }
        let snippet = (links.snippet)(document, path);
        let caret = position + snippet.len();
        let changes = ChangeSet::new(vec![Change {
            range: position..position,
            insert: snippet,
        }]);
        view.dispatch(
            Transaction::edit(changes, Some(Selection::cursor(caret)), UserEvent::Paste),
            cx,
        );
        true
    }
}

impl ViewPlugin for ImageDropAddon {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn on_applied(&mut self, applied: &Applied, _state: &EditorState) {
        if !applied.changes.is_empty() {
            self.cached = None;
            // The painted boundary belonged to the old text.
            self.painted = self.painted.map(|(revision, _)| (revision, None));
        }
    }

    fn overlay(
        &self,
        view: &EditorView,
        _window: &mut Window,
        _cx: &mut Context<EditorView>,
    ) -> Vec<AnyElement> {
        let Some((revision, Some(anchor))) = self.painted else {
            return Vec::new();
        };
        let Some(layout) = view.layout() else {
            return Vec::new();
        };
        if revision != view.state().revision {
            return Vec::new();
        }
        let origin = layout.bounds.origin;
        let accent = crate::theme::Theme::new(view.dark()).accent;
        let mark = anchor.mark;
        vec![
            div()
                .absolute()
                .left(mark.left() - origin.x)
                .top(mark.top() - origin.y)
                .w(mark.size.width)
                .h(mark.size.height)
                .rounded(px(1.))
                .bg(accent)
                .into_any_element(),
        ]
    }
}

#[cfg(test)]
mod unit_tests {
    use super::scroll_velocity;

    #[test]
    fn edge_scroll_ramps_to_480_px_per_second_within_48px() {
        assert_eq!(scroll_velocity(300., 0., 600.), 0.);
        assert_eq!(scroll_velocity(48., 0., 600.), 0.);
        assert_eq!(scroll_velocity(24., 0., 600.), -240.);
        assert_eq!(scroll_velocity(0., 0., 600.), -480.);
        assert_eq!(scroll_velocity(576., 0., 600.), 240.);
        assert_eq!(scroll_velocity(600., 0., 600.), 480.);
        assert_eq!(scroll_velocity(-1., 0., 600.), 0., "outside the view");
        // A 90px view has 30px zones.
        assert_eq!(scroll_velocity(15., 0., 90.), -240.);
    }
}
